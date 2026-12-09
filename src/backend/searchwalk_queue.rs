// A queue is exhausted once no worker can publish more children.
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

const CANCEL_RECHECK: Duration = Duration::from_millis(50);

pub(super) struct Queue<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
}

struct State<T> {
    pending: VecDeque<T>,
    active: usize,
    waiting: usize,
}

impl<T> Queue<T> {
    pub(super) fn new(pending: Vec<T>) -> Self {
        Self {
            state: Mutex::new(State {
                pending: pending.into(),
                active: 0,
                waiting: 0,
            }),
            ready: Condvar::new(),
        }
    }

    pub(super) fn take(&self, batch: &mut Vec<T>, limit: usize, cancel: &AtomicBool) -> bool {
        let mut state = self.state.lock().unwrap();
        loop {
            if cancel.load(Ordering::Relaxed) || (state.pending.is_empty() && state.active == 0) {
                return false;
            }
            if !state.pending.is_empty() {
                // Leave a share for workers that have no batch yet.
                let count = state.pending.len().div_ceil(state.waiting + 1).min(limit);
                batch.extend(state.pending.drain(..count));
                state.active += 1;
                return true;
            }
            state.waiting += 1;
            state = self.ready.wait_timeout(state, CANCEL_RECHECK).unwrap().0;
            state.waiting -= 1;
        }
    }

    pub(super) fn complete(&self, children: &mut Vec<T>) {
        let mut state = self.state.lock().unwrap();
        let added = children.len();
        state.pending.extend(children.drain(..));
        state.active -= 1;
        let wakes = if state.active == 0 && state.pending.is_empty() {
            state.waiting
        } else {
            state.waiting.min(added)
        };
        for _ in 0..wakes {
            self.ready.notify_one();
        }
    }
}
