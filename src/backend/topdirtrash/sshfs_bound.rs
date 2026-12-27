use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};

// None in the channel is one answered remote step, Some the finished work; timeout sets cancelled for the worker.
pub(super) fn run_bounded_cancellable<T: Send + 'static>(
    silence: Duration,
    f: impl FnOnce(&(dyn Fn() + Sync), &Arc<AtomicBool>) -> T + Send + 'static,
) -> Option<T> {
    run_with_stop(silence, None, f)
}

pub(super) fn run_with_stop<T: Send + 'static>(
    silence: Duration,
    stop: Option<&AtomicBool>,
    f: impl FnOnce(&(dyn Fn() + Sync), &Arc<AtomicBool>) -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancelled);
    std::thread::spawn(move || {
        let ping_tx = Mutex::new(tx.clone());
        let ping = || {
            if let Ok(guard) = ping_tx.lock() {
                let _ = guard.send(None);
            }
        };
        let done = f(&ping, &worker_cancel);
        let _ = tx.send(Some(done));
    });
    let mut last_answer = Instant::now();
    loop {
        let left = silence.saturating_sub(last_answer.elapsed());
        if left.is_zero() {
            break;
        }
        if stop.is_some_and(|flag| flag.load(Ordering::Acquire)) {
            cancelled.store(true, Ordering::Release);
        }
        let wait = stop.map_or(left, |_| left.min(Duration::from_millis(50)));
        match rx.recv_timeout(wait) {
            Ok(Some(done)) => return Some(done),
            Ok(None) => last_answer = Instant::now(),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    cancelled.store(true, Ordering::Release);
    None
}

pub(super) fn run_bounded<T: Send + 'static>(
    silence: Duration,
    f: impl FnOnce(&(dyn Fn() + Sync)) -> T + Send + 'static,
) -> Option<T> {
    run_bounded_cancellable(silence, move |answered, _| f(answered))
}
