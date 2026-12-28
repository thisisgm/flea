//! Windows stop flag and wake bell matching `plugin_runtime::stop`.
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

const IDLE_SLICE: Duration = Duration::from_millis(50);

pub(super) struct Stop {
    flag: AtomicBool,
    lock: Mutex<()>,
    wake: Condvar,
}

impl Stop {
    pub(super) fn new() -> Self {
        Self {
            flag: AtomicBool::new(false),
            lock: Mutex::new(()),
            wake: Condvar::new(),
        }
    }

    pub(super) fn set(&self) -> bool {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let was = self.flag.swap(true, Ordering::AcqRel);
        self.wake.notify_all();
        was
    }

    pub(super) fn is_set(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    pub(super) fn wait(&self, _fd: i32, _events: i16, deadline: Instant) {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || self.is_set() {
            return;
        }
        let guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.is_set() {
            let _ = self.wake.wait_timeout(guard, left);
        }
    }

    pub(super) fn wait_idle(
        &self,
        _child_fd: i32,
        _wake_fd: i32,
        left: Option<Duration>,
    ) -> (bool, bool) {
        if self.is_set() {
            return (false, true);
        }
        let wait = left.map_or(IDLE_SLICE, |d| d.min(IDLE_SLICE));
        let guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.is_set() {
            let _ = self.wake.wait_timeout(guard, wait);
        }
        (false, self.is_set())
    }
}

pub(super) struct WakeBell {
    rung: AtomicBool,
}

impl WakeBell {
    pub(super) fn new() -> Self {
        Self {
            rung: AtomicBool::new(false),
        }
    }

    pub(super) fn ring(&self) {
        self.rung.store(true, Ordering::Release);
    }

    pub(super) fn drain(&self) {
        self.rung.store(false, Ordering::Release);
    }

    pub(super) fn read_fd(&self) -> i32 {
        -1
    }
}
