use super::WalkProbes;
use crate::backend::events::{Event, Sender};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

impl WalkProbes {
    pub(crate) fn hold_wake_due(&self, indexed: usize) -> bool {
        self.indexed.load(Ordering::Relaxed) >= indexed
    }

    pub(super) fn publish_indexed(&self, indexed: usize) {
        let wake = self.next_hold_wake.load(Ordering::Relaxed);
        let crossed = indexed >= wake && !self.hold_wake_due(wake);
        self.indexed.store(indexed, Ordering::Relaxed);
        // Wake the loop at the crossing, even if the next periodic tick is after the hold cap.
        if crossed {
            self.notify_hold_progress();
        }
    }

    // The caller holds the index lock, as does publish_indexed, so rearming can't miss a crossing.
    pub(crate) fn rearm_hold_wake(&self, at: usize) {
        self.next_hold_wake.store(at, Ordering::Relaxed);
        if self.hold_wake_due(at) {
            self.notify_hold_progress();
        }
    }

    fn notify_hold_progress(&self) {
        if let Some(events) = self.progress_events.get() {
            self.notify_progress(events);
        }
    }
}

pub(super) struct Progress {
    stop: Arc<(Mutex<bool>, Condvar)>,
    handle: JoinHandle<()>,
}

impl Progress {
    pub(super) fn start(probes: Arc<WalkProbes>, events: Sender<Event>) -> Self {
        let _ = probes.progress_events.set(events.clone());
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let wait = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            #[cfg(test)]
            if probes.skip_progress_ticks {
                return;
            }
            let (lock, ready) = &*wait;
            let mut stopped = lock.lock().unwrap();
            while !*stopped && !probes.cancel.load(Ordering::Relaxed) {
                let interval = progress_interval(probes.indexed.load(Ordering::Relaxed));
                let waited = ready.wait_timeout(stopped, interval).unwrap();
                stopped = waited.0;
                if !*stopped && waited.1.timed_out() && !probes.notify_progress(&events) {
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
    const MEDIUM_INDEX_ROWS: usize = 10_000;
    const LARGE_INDEX_ROWS: usize = 100_000;
    const HUGE_INDEX_ROWS: usize = 1_000_000;
    const MEDIUM_INDEX_INTERVAL_MS: u64 = 250;
    const LARGE_INDEX_INTERVAL_MS: u64 = 500;
    const HUGE_INDEX_INTERVAL_MS: u64 = 1000;

    // Space out re-answers as the index grows to limit contention for the walker's index lock.
    Duration::from_millis(match indexed {
        0..MEDIUM_INDEX_ROWS => super::super::searchsession::BATCH_MS,
        MEDIUM_INDEX_ROWS..LARGE_INDEX_ROWS => MEDIUM_INDEX_INTERVAL_MS,
        LARGE_INDEX_ROWS..HUGE_INDEX_ROWS => LARGE_INDEX_INTERVAL_MS,
        _ => HUGE_INDEX_INTERVAL_MS,
    })
}
