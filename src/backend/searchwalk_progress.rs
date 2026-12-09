use super::WalkProbes;
use crate::backend::events::{Event, Sender};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub(super) struct Progress {
    stop: Arc<(Mutex<bool>, Condvar)>,
    handle: JoinHandle<()>,
}

impl Progress {
    pub(super) fn start(probes: Arc<WalkProbes>, events: Sender<Event>) -> Self {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let wait = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let (lock, ready) = &*wait;
            let mut stopped = lock.lock().unwrap();
            while !*stopped && !probes.cancel.load(Ordering::Relaxed) {
                let interval = progress_interval(probes.indexed.load(Ordering::Relaxed));
                let waited = ready.wait_timeout(stopped, interval).unwrap();
                stopped = waited.0;
                if !*stopped && waited.1.timed_out() && !probes.notify_walked(&events) {
                    break;
                }
            }
        });
        Self { stop, handle }
    }

    pub(super) fn stop(self) {
        *self.stop.0.lock().unwrap() = true;
        self.stop.1.notify_all();
        let _ = self.handle.join();
    }
}

fn progress_interval(indexed: usize) -> Duration {
    Duration::from_millis(match indexed {
        0..10_000 => super::super::searchsession::BATCH_MS,
        10_000..100_000 => 250,
        100_000..1_000_000 => 500,
        _ => 1000,
    })
}
