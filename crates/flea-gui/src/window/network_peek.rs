//! Dedicated bounded OS-thread directory peeks so a stalled GVFS mount never blocks GPUI's background executor.
use std::sync::atomic::{AtomicUsize, Ordering};

/// Cap concurrent OS peek threads so repeated stalled GVFS mounts cannot leak unbounded threads.
const MAX_PEEK_THREADS: usize = 4;

static PEEK_THREADS: AtomicUsize = AtomicUsize::new(0);

struct PeekPermit;

impl Drop for PeekPermit {
    fn drop(&mut self) {
        PEEK_THREADS.fetch_sub(1, Ordering::AcqRel);
        #[cfg(test)]
        test_support::notify_permit_released();
    }
}

fn acquire_permit() -> Option<PeekPermit> {
    let mut active = PEEK_THREADS.load(Ordering::Acquire);
    while active < MAX_PEEK_THREADS {
        match PEEK_THREADS.compare_exchange_weak(
            active,
            active + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Some(PeekPermit),
            Err(observed) => active = observed,
        }
    }
    None
}

/// Reads up to `count` entry names on a dedicated OS thread; dropping the returned receiver abandons a slow mount cleanly.
pub(crate) fn read_dir(path: String, count: usize) -> async_channel::Receiver<(Vec<String>, bool)> {
    let (done, ready) = async_channel::bounded(1);
    let Some(permit) = acquire_permit() else {
        return ready;
    };
    let _ = std::thread::Builder::new()
        .name("flea-net-peek".into())
        .spawn(move || {
            let result = match std::fs::read_dir(&path) {
                Ok(entries) => (
                    entries
                        .filter_map(Result::ok)
                        .take(count)
                        .map(|entry| entry.file_name().to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    false,
                ),
                Err(_) => (Vec::new(), true),
            };
            #[cfg(test)]
            let after_send = test_support::pause_before_send(&path, &result, &done);
            let _sent = done.try_send(result).is_ok();
            drop(permit);
            #[cfg(test)]
            if let Some(exited) = after_send {
                let _ = exited.send(_sent);
            }
        });
    ready
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::PEEK_THREADS;
    use std::marker::PhantomData;
    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Condvar, Mutex, MutexGuard, OnceLock};
    use std::thread::ThreadId;
    use std::time::{Duration, Instant};

    /// Generous deadlock watchdog; never a tight scheduling poll.
    pub(crate) const WATCHDOG: Duration = Duration::from_secs(5);

    enum WorkerCmd {
        IsReceiverClosed(mpsc::Sender<bool>),
        Release,
    }

    struct PausedEvent {
        thread_id: ThreadId,
        thread_name: String,
        path: String,
        entries: Vec<String>,
        failed: bool,
        cmd_tx: mpsc::Sender<WorkerCmd>,
        exited_rx: mpsc::Receiver<bool>,
    }

    static TEST_SERIAL: OnceLock<Mutex<()>> = OnceLock::new();
    static HOOK_SLOT: OnceLock<Mutex<Option<mpsc::Sender<PausedEvent>>>> = OnceLock::new();
    static PERMIT_WAIT: OnceLock<(Mutex<()>, Condvar)> = OnceLock::new();

    fn serial() -> &'static Mutex<()> {
        TEST_SERIAL.get_or_init(|| Mutex::new(()))
    }

    fn hook_slot() -> &'static Mutex<Option<mpsc::Sender<PausedEvent>>> {
        HOOK_SLOT.get_or_init(|| Mutex::new(None))
    }

    fn permit_wait() -> &'static (Mutex<()>, Condvar) {
        PERMIT_WAIT.get_or_init(|| (Mutex::new(()), Condvar::new()))
    }

    pub(super) fn notify_permit_released() {
        let (lock, cvar) = permit_wait();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        cvar.notify_all();
    }

    pub(super) fn pause_before_send(
        path: &str,
        result: &(Vec<String>, bool),
        done: &async_channel::Sender<(Vec<String>, bool)>,
    ) -> Option<mpsc::Sender<bool>> {
        let entered_tx = hook_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()?;
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (exited_tx, exited_rx) = mpsc::channel();
        let event = PausedEvent {
            thread_id: std::thread::current().id(),
            thread_name: std::thread::current().name().unwrap_or_default().to_owned(),
            path: path.to_owned(),
            entries: result.0.clone(),
            failed: result.1,
            cmd_tx,
            exited_rx,
        };
        if entered_tx.send(event).is_err() {
            return None;
        }
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                WorkerCmd::IsReceiverClosed(reply) => {
                    let _ = reply.send(done.is_closed());
                }
                WorkerCmd::Release => break,
            }
        }
        Some(exited_tx)
    }

    pub(crate) fn active_threads() -> usize {
        PEEK_THREADS.load(Ordering::Acquire)
    }

    /// Serializes tests sharing `PEEK_THREADS` and waits for all worker permits to drain on drop.
    pub(crate) struct PeekTestGuard {
        _lock: MutexGuard<'static, ()>,
    }

    pub(crate) fn lock() -> PeekTestGuard {
        let guard = serial().lock().unwrap_or_else(|e| e.into_inner());
        let out = PeekTestGuard { _lock: guard };
        out.wait_idle();
        out
    }

    impl PeekTestGuard {
        pub(crate) fn intercept(&self) -> PeekIntercept<'_> {
            let (tx, rx) = mpsc::channel();
            *hook_slot().lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
            PeekIntercept {
                rx,
                _guard: PhantomData,
            }
        }

        pub(crate) fn wait_idle(&self) {
            let (lock, cvar) = permit_wait();
            let deadline = Instant::now() + WATCHDOG;
            let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
            while PEEK_THREADS.load(Ordering::Acquire) != 0 {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    panic!(
                        "network_peek workers did not exit within {WATCHDOG:?} (active={})",
                        PEEK_THREADS.load(Ordering::Acquire)
                    );
                };
                let (next, _) = cvar
                    .wait_timeout(held, left)
                    .unwrap_or_else(|e| e.into_inner());
                held = next;
            }
        }
    }

    impl Drop for PeekTestGuard {
        fn drop(&mut self) {
            *hook_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
            let (lock, cvar) = permit_wait();
            let deadline = Instant::now() + WATCHDOG;
            let mut held = lock.lock().unwrap_or_else(|e| e.into_inner());
            while PEEK_THREADS.load(Ordering::Acquire) != 0 {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    break;
                };
                let (next, _) = cvar
                    .wait_timeout(held, left)
                    .unwrap_or_else(|e| e.into_inner());
                held = next;
            }
        }
    }

    pub(crate) struct PeekIntercept<'a> {
        rx: mpsc::Receiver<PausedEvent>,
        _guard: PhantomData<&'a PeekTestGuard>,
    }

    impl PeekIntercept<'_> {
        pub(crate) fn wait_ready(&self) -> PausedPeek<'_> {
            self.try_wait_ready(WATCHDOG)
                .expect("network_peek worker did not reach pause hook within watchdog")
        }

        pub(crate) fn try_wait_ready(&self, timeout: Duration) -> Option<PausedPeek<'_>> {
            let event = self.rx.recv_timeout(timeout).ok()?;
            Some(PausedPeek {
                event,
                _intercept: PhantomData,
            })
        }
    }

    impl Drop for PeekIntercept<'_> {
        fn drop(&mut self) {
            *hook_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    pub(crate) struct PausedPeek<'a> {
        event: PausedEvent,
        _intercept: PhantomData<&'a ()>,
    }

    impl PausedPeek<'_> {
        pub(crate) fn thread_id(&self) -> ThreadId {
            self.event.thread_id
        }

        pub(crate) fn thread_name(&self) -> &str {
            &self.event.thread_name
        }

        pub(crate) fn path(&self) -> &str {
            &self.event.path
        }

        pub(crate) fn entries(&self) -> &[String] {
            &self.event.entries
        }

        pub(crate) fn failed(&self) -> bool {
            self.event.failed
        }

        pub(crate) fn is_receiver_closed(&self) -> bool {
            let (tx, rx) = mpsc::channel();
            self.event
                .cmd_tx
                .send(WorkerCmd::IsReceiverClosed(tx))
                .expect("paused network_peek worker exited unexpectedly");
            rx.recv_timeout(WATCHDOG)
                .expect("paused network_peek worker did not answer receiver state")
        }

        pub(crate) fn release_and_wait(self) -> bool {
            self.event
                .cmd_tx
                .send(WorkerCmd::Release)
                .expect("paused network_peek worker exited before release");
            self.event
                .exited_rx
                .recv_timeout(WATCHDOG)
                .expect("paused network_peek worker did not complete send within watchdog")
        }
    }
}
