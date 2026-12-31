//! What a window changed in the machine's AirDrop state, written off its thread in the order it changed.
use super::{Lock, Probe, Radio, Seen, Shared, STATE, STOP};
use std::fs::File;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

pub(super) fn state_body(
    token: &str,
    radio: Radio,
    card: &str,
    folder: &str,
    audience: Option<&str>,
) -> String {
    format!(
        "{token}\n{}\n{card}\n{}\n{folder}",
        word(radio),
        audience.unwrap_or_default()
    )
}

fn word(radio: Radio) -> &'static str {
    match radio {
        Radio::On => "on",
        Radio::Off => "stopping",
        Radio::Starting => "starting",
    }
}

// Sample input: "4242-1\non\nAX210\ncontacts\n/tmp/Inbox".
pub(super) fn read_state(dir: &Path) -> Option<Seen> {
    let body = std::fs::read_to_string(dir.join(STATE)).ok()?;
    let mut lines = body.splitn(5, '\n');
    let token = lines.next().filter(|token| !token.is_empty())?.to_string();
    let radio = match lines.next() {
        Some("on") => Radio::On,
        Some("stopping") => Radio::Off,
        _ => Radio::Starting,
    };
    let card = lines.next().unwrap_or_default().to_string();
    let audience = match lines.next() {
        Some("everyone") => Some("everyone"),
        Some("contacts") => Some("contacts"),
        _ => None,
    };
    let folder = lines.next().unwrap_or_default().to_string();
    Some(Seen {
        radio,
        stopping: radio == Radio::Off,
        card,
        audience,
        folder,
        owner_token: Some(token),
        stop: None,
    })
}

// A look took the lock, or found the shared directory unusable so the radio keeps to this window.
pub(crate) enum Claim {
    Lock(Lock),
    Local,
}

// Owns pending AirDrop writes and the radio lock so dispatch failures never drop the lock early.
struct FlushJob {
    probe: Option<Probe>,
    dir: Option<PathBuf>,
    before: Option<async_channel::Receiver<()>>,
    writes: Vec<Write>,
    lock: Option<Lock>,
    executor: Option<gpui::BackgroundExecutor>,
}

impl FlushJob {
    fn run_writes(&mut self, ask_stop: bool) {
        if let Some(dir) = &self.dir {
            for write in std::mem::take(&mut self.writes) {
                write.run(dir);
            }
        }
        if ask_stop
            && self.lock.is_some()
            && let Some(probe) = self.probe.take()
        {
            probe.ask_stop();
        }
    }

    fn release_lock(&mut self) {
        if let Some(lock) = self.lock.take() {
            finish_lock(self.dir.take(), lock);
        }
    }

    fn finish_blocking(mut self, ask_stop: bool) {
        if let Some(before) = self.before.take() {
            let _ = before.recv_blocking();
        }
        self.run_writes(ask_stop);
        self.release_lock();
    }

    /// Runs off-thread via a fresh flush thread, falling back to the existing executor pool; returns `Some(self)` if still owned.
    fn dispatch_after(
        self,
        ask_stop: bool,
        release_rx: Option<async_channel::Receiver<()>>,
        #[cfg(test)] fail_spawn: Option<&Arc<std::sync::atomic::AtomicBool>>,
    ) -> Option<Self> {
        let slot = Arc::new(Mutex::new(Some((self, release_rx))));
        let worker_slot = slot.clone();
        let spawned = spawn_flush_thread(
            #[cfg(test)]
            fail_spawn,
            move || {
                let Some((mut job, release_rx)) = worker_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                else {
                    return;
                };
                if let Some(before) = job.before.take() {
                    let _ = before.recv_blocking();
                }
                job.run_writes(ask_stop);
                if let Some(release_rx) = release_rx {
                    let _ = release_rx.recv_blocking();
                }
                job.release_lock();
            },
        );
        if spawned.is_ok() {
            return None;
        }
        let (mut job, release_rx) = slot.lock().unwrap_or_else(PoisonError::into_inner).take()?;
        if let Some(executor) = job.executor.take() {
            executor
                .spawn(async move {
                    if let Some(before) = job.before.take() {
                        let _ = before.recv().await;
                    }
                    job.run_writes(ask_stop);
                    if let Some(release_rx) = release_rx {
                        let _ = release_rx.recv().await;
                    }
                    job.release_lock();
                })
                .detach();
            return None;
        }
        Some(job)
    }
}

// The radio of a window that has gone, still locked until its queued writes finish and its runs exit.
pub(crate) struct LetGo {
    probe: Option<Probe>,
    dir: Option<PathBuf>,
    before: Option<async_channel::Receiver<()>>,
    writes: Vec<Write>,
    lock: Option<Lock>,
    executor: Option<gpui::BackgroundExecutor>,
    #[cfg(test)]
    fail_flush_spawn: Option<Arc<std::sync::atomic::AtomicBool>>,
}

// Holds the radio lock until preceding queued writes complete and the reaper releases it after all runs exit.
pub(crate) struct Held {
    release_tx: Option<async_channel::Sender<()>>,
    deferred: Option<FlushJob>,
    direct: Option<(Option<PathBuf>, Lock)>,
}

fn is_pending(before: &Option<async_channel::Receiver<()>>) -> bool {
    before
        .as_ref()
        .is_some_and(|rx| matches!(rx.try_recv(), Err(async_channel::TryRecvError::Empty)))
}

fn finish_lock(dir: Option<PathBuf>, lock: Lock) {
    if let Some(dir) = dir {
        Write::Release(lock).run(&dir);
    } else {
        drop(lock);
    }
}

fn spawn_flush_thread(
    #[cfg(test)] fail_spawn: Option<&Arc<std::sync::atomic::AtomicBool>>,
    work: impl FnOnce() + Send + 'static,
) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(flag) = fail_spawn {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        return Err(std::io::Error::other("injected flush thread spawn failure"));
    }
    std::thread::Builder::new()
        .name("flea-airdrop-flush".into())
        .spawn(work)
        .map(|_| ())
}

impl Shared {
    // A closing window's radio, carrying its queued state writes and prior I/O chain with its lock.
    pub(crate) fn let_go(&mut self) -> LetGo {
        let probe = Some(self.probe());
        let lock = self.lock.take();
        let (dir, writes) = self
            .writes()
            .map_or((self.dir.clone(), Vec::new()), |(dir, writes)| {
                (Some(dir), writes)
            });
        let before = if lock.is_some() || !writes.is_empty() {
            self.io.take()
        } else {
            None
        };
        LetGo {
            probe,
            dir,
            before,
            writes,
            lock,
            executor: self.executor.clone(),
            #[cfg(test)]
            fail_flush_spawn: None,
        }
    }
}

impl LetGo {
    pub(crate) fn executor(&self) -> Option<gpui::BackgroundExecutor> {
        self.executor.clone()
    }

    #[cfg(test)]
    pub(crate) fn fail_flush_spawn(&mut self, triggered: Arc<std::sync::atomic::AtomicBool>) {
        self.fail_flush_spawn = Some(triggered);
    }

    fn take_job(&mut self) -> FlushJob {
        FlushJob {
            probe: self.probe.take(),
            dir: self.dir.take(),
            before: self.before.take(),
            writes: std::mem::take(&mut self.writes),
            lock: self.lock.take(),
            executor: self.executor.take(),
        }
    }

    // Other windows read a stop asked of this owner as stopping, strictly after any queued state writes land.
    pub(crate) fn announced(mut self) -> Held {
        #[cfg(test)]
        let fail_spawn = self.fail_flush_spawn.take();
        let mut job = self.take_job();
        if is_pending(&job.before) {
            let (release_tx, release_rx) = async_channel::bounded::<()>(1);
            return match job.dispatch_after(
                true,
                Some(release_rx),
                #[cfg(test)]
                fail_spawn.as_ref(),
            ) {
                None => Held {
                    release_tx: Some(release_tx),
                    deferred: None,
                    direct: None,
                },
                Some(job) => Held {
                    release_tx: None,
                    deferred: Some(job),
                    direct: None,
                },
            };
        }
        job.run_writes(true);
        Held {
            release_tx: None,
            deferred: None,
            direct: job.lock.take().map(|lock| (job.dir.take(), lock)),
        }
    }
}

impl Drop for LetGo {
    fn drop(&mut self) {
        if self.lock.is_none() && self.writes.is_empty() {
            return;
        }
        #[cfg(test)]
        let fail_spawn = self.fail_flush_spawn.take();
        let job = self.take_job();
        if is_pending(&job.before) {
            if let Some(job) = job.dispatch_after(
                false,
                None,
                #[cfg(test)]
                fail_spawn.as_ref(),
            ) {
                job.finish_blocking(false);
            }
        } else {
            job.finish_blocking(false);
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.release_tx.take());
        if let Some(job) = self.deferred.take() {
            job.finish_blocking(true);
        }
        if let Some((dir, lock)) = self.direct.take() {
            finish_lock(dir, lock);
        }
    }
}

// One change to the machine's state, carried to the background executor with all it needs.
pub(crate) enum Write {
    // The owner's token, radio and card; a new owner's first one clears a stop asked of an earlier owner.
    State { body: String, fresh: bool },
    // the CLI has exited, or an On did not use the lock its look took: the state goes first, then the lock.
    Release(Lock),
}

impl Write {
    pub(crate) fn run(self, dir: &Path) {
        let remove = |names: &[&str]| {
            for name in names {
                let _ = std::fs::remove_file(dir.join(name));
            }
        };
        match self {
            Write::State { body, fresh } => {
                if fresh {
                    remove(&[STOP]);
                }
                let temp = dir.join("airdrop.state.new");
                let written = File::create(&temp)
                    .and_then(|mut f| f.write_all(body.as_bytes()))
                    .and_then(|()| std::fs::rename(&temp, dir.join(STATE)));
                if let Err(error) = written {
                    eprintln!("flea: AirDrop could not share its state: {error}");
                }
            }
            Write::Release(lock) => {
                remove(&[STATE, STOP]);
                drop(lock);
            }
        }
    }
}

impl Drop for Shared {
    // A closing window has no chain left, so its last writes run on a thread of their own after the ones under way.
    fn drop(&mut self) {
        self.release();
        let Some((dir, writes)) = self.writes() else {
            return;
        };
        let job = FlushJob {
            probe: None,
            dir: Some(dir),
            before: self.io.take(),
            writes,
            lock: None,
            executor: self.executor.take(),
        };
        if let Some(job) = job.dispatch_after(
            false,
            None,
            #[cfg(test)]
            None,
        ) {
            job.finish_blocking(false);
        }
    }
}
