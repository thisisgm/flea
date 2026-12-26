//! One bounded remote call: its worker, the race between its answer and the limit, and the clock each answered item resets.
use super::{clear_stuck, internal_failure, is_stuck, mark_stuck, not_responding, STUCK_TTL};
use crate::backend::mountinfo::MountTable;
use crate::error::FleaError;
use flea::bytename::ExactText as _;
use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type ReadLaunch<'a> = &'a mut dyn FnMut(Box<dyn FnOnce() + Send>) -> bool;
// How often a waiting call looks at its cancel.
const STOP_POLL: Duration = Duration::from_millis(25);
// One delivery decided once: the worker claims DELIVERED before its send, the loop claims ABANDONED on its timeout.
const PENDING: u8 = 0;
const DELIVERED: u8 = 1;
const ABANDONED: u8 = 2;
// The shared state both sides race on, so a value delivered beside a timeout is taken and never dropped.
pub(super) struct Delivery {
    state: AtomicU8,
}
impl Delivery {
    pub(super) fn new() -> Delivery {
        Delivery {
            state: AtomicU8::new(PENDING),
        }
    }
    // Worker side, run before the send: true means send, false means the loop gave up and the value goes back.
    pub(super) fn worker_claim(&self) -> bool {
        self.state
            .compare_exchange(PENDING, DELIVERED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
    // Loop side, run on a timeout: true means abandoned, false means the worker delivered and the value is taken.
    pub(super) fn loop_abandon(&self) -> bool {
        self.state
            .compare_exchange(PENDING, ABANDONED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

// Resets a remote read's silence clock whenever one item answers, and tells workers when the caller gave up.
pub(crate) struct Pace {
    decided: Arc<Delivery>,
    beat_pending: Arc<AtomicBool>,
    beat: Option<Box<dyn Fn() + Send + Sync>>,
    sshfs: bool,
    limit_ms: f64,
}
impl Pace {
    fn inline(sshfs: bool, silence: Duration) -> Self {
        Self {
            decided: Arc::new(Delivery::new()),
            beat_pending: Arc::new(AtomicBool::new(false)),
            beat: None,
            sshfs,
            limit_ms: silence.as_secs_f64() * 1000.0,
        }
    }
    pub(crate) fn beat(&self) {
        if self.stopped() {
            return;
        }
        if let Some(beat) = &self.beat
            && !self.beat_pending.load(Ordering::Acquire)
            && !self.beat_pending.swap(true, Ordering::AcqRel)
        {
            beat();
        }
    }
    pub(crate) fn stopped(&self) -> bool {
        self.decided.state.load(Ordering::Acquire) != PENDING
    }
    pub(crate) fn is_sshfs(&self) -> bool {
        self.sshfs
    }
    pub(crate) fn limit_ms(&self) -> f64 {
        self.limit_ms
    }
    #[cfg(test)]
    pub(crate) fn test_stoppable() -> Arc<Self> {
        Self::test_with(false, super::CALL_DEADLINE)
    }
    #[cfg(test)]
    pub(crate) fn test_with(sshfs: bool, silence: Duration) -> Arc<Self> {
        Arc::new(Self::inline(sshfs, silence))
    }
    #[cfg(test)]
    pub(crate) fn stop_for_test(&self) {
        self.decided.loop_abandon();
    }
}

#[cfg(test)]
thread_local! {
    static TEST_CAP_LIMIT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) struct ReadCapLimitGuard(Option<Duration>);

#[cfg(test)]
impl Drop for ReadCapLimitGuard {
    fn drop(&mut self) {
        TEST_CAP_LIMIT.with(|slot| slot.set(self.0));
    }
}

#[cfg(test)]
pub(crate) fn test_hold_read_cap_limit(limit: Duration) -> ReadCapLimitGuard {
    ReadCapLimitGuard(TEST_CAP_LIMIT.with(|slot| slot.replace(Some(limit))))
}

// Lets a waiting quit or stdin close cap an active paced read's total runtime and wake its wait loop.
pub(crate) struct ReadCap {
    armed: AtomicBool,
    #[cfg(test)]
    test_limit: Option<Duration>,
    wake: Mutex<Option<Box<dyn Fn() + Send>>>,
}

impl Default for ReadCap {
    fn default() -> Self {
        Self {
            armed: AtomicBool::new(false),
            #[cfg(test)]
            test_limit: TEST_CAP_LIMIT.with(|slot| slot.get()),
            wake: Mutex::new(None),
        }
    }
}

impl ReadCap {
    pub(crate) fn arm(&self) {
        let wake = match self.wake.lock() {
            Ok(mut slot) => {
                self.armed.store(true, Ordering::Release);
                slot.take()
            }
            Err(_) => {
                self.armed.store(true, Ordering::Release);
                None
            }
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    pub(crate) fn armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }

    fn watch(&self, wake: Box<dyn Fn() + Send>) {
        if let Ok(mut slot) = self.wake.lock()
            && !self.armed.load(Ordering::Acquire)
        {
            *slot = Some(wake);
        }
    }

    fn clear(&self) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = None;
        }
    }
}

struct CapGuard<'a>(Option<&'a ReadCap>);
impl Drop for CapGuard<'_> {
    fn drop(&mut self) {
        if let Some(cap) = self.0 {
            cap.clear();
        }
    }
}

enum Msg<T> {
    Beat,
    Cap,
    Value(T),
}

pub(crate) fn is_sshfs_in(path: &Path, table: &MountTable) -> bool {
    table
        .enclosing_spelled(path)
        .is_some_and(|entry| entry.fstype().eq_ignore_ascii_case("fuse.sshfs"))
}

// Fails only after `silence` without any single answered item; each beat resets the clock.
pub(crate) fn call_paced_in<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    where_: &str,
    silence: Duration,
    f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static,
) -> Result<T, FleaError> {
    call_paced_capped_in(path, table, where_, silence, None, f)
}

// Same silence-paced call, with an optional ReadCap that bounds total runtime once quit is waiting.
pub(crate) fn call_paced_capped_in<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    where_: &str,
    silence: Duration,
    cap: Option<Arc<ReadCap>>,
    f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static,
) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io(path);
    let sshfs = remote && is_sshfs_in(path, table);
    run_paced(
        path,
        mount,
        remote,
        sshfs,
        where_,
        silence,
        STUCK_TTL,
        cap,
        None,
        |_: T| {},
        f, None,
    )
}

// A call that never beats has its silence limit as its whole deadline.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_bounded<T: Send + 'static>(
    path: &Path,
    mount: Cow<'_, Path>,
    remote: bool,
    where_: &str,
    deadline: Duration,
    ttl: Duration,
    late: impl FnOnce(T) + Send + 'static,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, FleaError> {
    run_paced(
        path,
        mount,
        remote,
        false,
        where_,
        deadline,
        ttl,
        None,
        None,
        late,
        move |_| f(), None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_paced<T: Send + 'static>(
    path: &Path,
    mount: Cow<'_, Path>,
    remote: bool,
    sshfs: bool,
    where_: &str,
    silence: Duration,
    ttl: Duration,
    cap: Option<Arc<ReadCap>>,
    stop: Option<&dyn Fn() -> bool>,
    late: impl FnOnce(T) + Send + 'static,
    f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static,
    launch: Option<ReadLaunch<'_>>,
) -> Result<T, FleaError> {
    #[cfg(test)]
    super::note_call();
    let cancelled = || crate::backend::opsreq::op_err(where_, &path.exact_text(), "cancelled");
    // Checked before the worker exists, so a call already cancelled can neither win the race nor touch the disk.
    if stop.is_some_and(|stop| stop()) {
        return Err(cancelled());
    }
    if is_stuck(&mount, ttl) {
        return Err(not_responding(where_, path, &mount));
    }
    if !remote {
        return Ok(f(&Arc::new(Pace::inline(sshfs, silence))));
    }
    let decided = Arc::new(Delivery::new());
    let worker = Arc::clone(&decided);
    let beat_pending = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel::<Msg<T>>();
    // Strong sender lives only inside worker's Pace so a worker panic still drops all senders.
    let beat_tx = Arc::new(Mutex::new(tx.clone()));
    let _cap_guard = CapGuard(cap.as_deref());
    if let Some(cap) = &cap {
        let weak = Arc::downgrade(&beat_tx);
        cap.watch(Box::new(move || {
            if let Some(sender) = weak.upgrade()
                && let Ok(guard) = sender.lock()
            {
                let _ = guard.send(Msg::Cap);
            }
        }));
    }
    let pace = Arc::new(Pace {
        decided: Arc::clone(&decided),
        beat_pending: Arc::clone(&beat_pending),
        beat: Some(Box::new(move || {
            if let Ok(guard) = beat_tx.lock() {
                let _ = guard.send(Msg::Beat);
            }
        })),
        sshfs,
        limit_ms: silence.as_secs_f64() * 1000.0,
    });
    let work = move || {
        let value = f(&pace);
        drop(pace);
        if worker.worker_claim() {
            let _ = tx.send(Msg::Value(value));
        } else {
            late(value);
        }
    };
    if !match launch {
        Some(launch) => launch(Box::new(work)),
        None => std::thread::Builder::new().spawn(work).is_ok(),
    } {
        return Err(internal_failure(where_, path));
    }
    let started = Instant::now();
    let mut last_beat = started;
    #[cfg(test)]
    let total_limit = cap.as_ref().and_then(|c| c.test_limit).unwrap_or(silence);
    #[cfg(not(test))]
    let total_limit = silence;
    let mut taken = false;
    loop {
        // Once the worker claimed the delivery its value is on the way, so the last wait has no limit.
        if taken {
            match rx.recv() {
                Ok(Msg::Value(value)) => {
                    clear_stuck(&mount);
                    return Ok(value);
                }
                Ok(Msg::Beat | Msg::Cap) => continue,
                Err(_) => return Err(internal_failure(where_, path)),
            }
        }
        if stop.is_some_and(|stop| stop()) {
            if decided.loop_abandon() {
                return Err(cancelled());
            }
            taken = true;
            continue;
        }
        let now = Instant::now();
        let silence_left = silence.saturating_sub(now.saturating_duration_since(last_beat));
        let cap_left = cap
            .as_ref()
            .filter(|c| c.armed())
            .map(|_| total_limit.saturating_sub(now.saturating_duration_since(started)));
        let wait = cap_left.map_or(silence_left, |left| silence_left.min(left));
        if wait.is_zero() {
            if decided.loop_abandon() {
                if silence_left.is_zero() {
                    mark_stuck(&mount);
                }
                return Err(not_responding(where_, path, &mount));
            }
            taken = true;
            continue;
        }
        match rx.recv_timeout(stop.map_or(wait, |_| wait.min(STOP_POLL))) {
            Ok(Msg::Beat) => {
                beat_pending.store(false, Ordering::Release);
                last_beat = Instant::now();
            }
            Ok(Msg::Cap) => {}
            Ok(Msg::Value(value)) => {
                clear_stuck(&mount);
                return Ok(value);
            }
            // A panic drops tx; only true silence marks the mount stuck, never a quit cap on a beating read.
            Err(RecvTimeoutError::Timeout) => {
                let now = Instant::now();
                let silent = now.saturating_duration_since(last_beat) >= silence;
                let capped = cap.as_ref().is_some_and(|c| c.armed())
                    && now.saturating_duration_since(started) >= total_limit;
                if !silent && !capped {
                    continue;
                }
                if decided.loop_abandon() {
                    if silent {
                        mark_stuck(&mount);
                    }
                    return Err(not_responding(where_, path, &mount));
                }
                taken = true;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(internal_failure(where_, path)),
        }
    }
}
