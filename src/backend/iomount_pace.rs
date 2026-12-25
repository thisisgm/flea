//! One bounded remote call: its worker, the race between its answer and the limit, and the clock each answered item resets.
use super::{clear_stuck, internal_failure, is_stuck, mark_stuck, not_responding, STUCK_TTL};
use crate::backend::mountinfo::MountTable;
use crate::error::FleaError;
use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
    beat: Option<Box<dyn Fn() + Send + Sync>>,
}
impl Pace {
    fn inline() -> Self {
        Self {
            decided: Arc::new(Delivery::new()),
            beat: None,
        }
    }
    pub(crate) fn beat(&self) {
        if let Some(beat) = &self.beat {
            beat();
        }
    }
    pub(crate) fn stopped(&self) -> bool {
        self.decided.state.load(Ordering::Acquire) != PENDING
    }
    #[cfg(test)]
    pub(crate) fn test_stoppable() -> Arc<Self> {
        Arc::new(Self::inline())
    }
    #[cfg(test)]
    pub(crate) fn stop_for_test(&self) {
        self.decided.loop_abandon();
    }
}

// Fails only after `silence` without any single answered item; each beat resets the clock.
pub(crate) fn call_paced_in<T: Send + 'static>(
    path: &Path,
    table: &MountTable,
    where_: &str,
    silence: Duration,
    f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static,
) -> Result<T, FleaError> {
    let (mount, remote) = table.classify_io(path);
    run_paced(
        path,
        mount,
        remote,
        where_,
        silence,
        STUCK_TTL,
        |_: T| {},
        f,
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
        where_,
        deadline,
        ttl,
        late,
        move |_| f(),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_paced<T: Send + 'static>(
    path: &Path,
    mount: Cow<'_, Path>,
    remote: bool,
    where_: &str,
    silence: Duration,
    ttl: Duration,
    late: impl FnOnce(T) + Send + 'static,
    f: impl FnOnce(&Arc<Pace>) -> T + Send + 'static,
) -> Result<T, FleaError> {
    #[cfg(test)]
    super::note_call();
    if is_stuck(&mount, ttl) {
        return Err(not_responding(where_, path, &mount));
    }
    if !remote {
        return Ok(f(&Arc::new(Pace::inline())));
    }
    let decided = Arc::new(Delivery::new());
    let worker = Arc::clone(&decided);
    let (tx, rx) = channel::<Option<T>>();
    let beat_tx = Mutex::new(tx.clone());
    let pace = Arc::new(Pace {
        decided: Arc::clone(&decided),
        beat: Some(Box::new(move || {
            if let Ok(guard) = beat_tx.lock() {
                let _ = guard.send(None);
            }
        })),
    });
    let spawned = std::thread::Builder::new().spawn(move || {
        let value = f(&pace);
        drop(pace);
        if worker.worker_claim() {
            let _ = tx.send(Some(value));
        } else {
            late(value);
        }
    });
    if spawned.is_err() {
        return Err(internal_failure(where_, path));
    }
    let mut taken = false;
    loop {
        // Once the worker claimed the delivery its value is on the way, so the last wait has no limit.
        let next = if taken {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(silence)
        };
        match next {
            Ok(None) => continue,
            Ok(Some(value)) => {
                clear_stuck(&mount);
                return Ok(value);
            }
            // A panic drops tx, so only silence still running marks the mount stuck; a delivery racing it is taken.
            Err(RecvTimeoutError::Timeout) if decided.loop_abandon() => {
                mark_stuck(&mount);
                return Err(not_responding(where_, path, &mount));
            }
            Err(RecvTimeoutError::Timeout) => taken = true,
            Err(RecvTimeoutError::Disconnected) => return Err(internal_failure(where_, path)),
        }
    }
}
