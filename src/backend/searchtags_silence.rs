// Remote tag reads rearm only after an answer. Poll for cancellation while the mount is silent.
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const STOP_POLL: Duration = Duration::from_millis(50);

pub(super) struct Silence {
    limit: Duration,
    last: Instant,
}

impl Silence {
    pub(super) fn new(limit: Duration) -> Self {
        Self { limit, last: now() }
    }

    pub(super) fn remaining(&self) -> Duration {
        self.limit.saturating_sub(now().duration_since(self.last))
    }

    pub(super) fn restart(&mut self) {
        self.last = now();
    }

    pub(super) fn recv<T>(&self, rx: &Receiver<T>, wait: Duration) -> Result<T, RecvTimeoutError> {
        let wait = wait.min(STOP_POLL);
        #[cfg(test)]
        if let Some(result) = TEST_CLOCK.with_borrow_mut(|clock| {
            clock.as_mut().map(|clock| clock.recv(rx, wait))
        }) {
            return result;
        }
        rx.recv_timeout(wait)
    }
}

fn now() -> Instant {
    #[cfg(test)]
    if let Some(now) = TEST_CLOCK.with_borrow(|clock| clock.as_ref().map(|clock| clock.now)) {
        return now;
    }
    Instant::now()
}

#[cfg(test)]
thread_local! {
    static TEST_CLOCK: std::cell::RefCell<Option<TestClock>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
struct TestClock {
    now: Instant,
    delays: std::collections::VecDeque<Duration>,
}

#[cfg(test)]
impl TestClock {
    fn recv<T>(&mut self, rx: &Receiver<T>, wait: Duration) -> Result<T, RecvTimeoutError> {
        if let Some(delay) = self.delays.front_mut() {
            if *delay < wait {
                self.now += self.delays.pop_front().unwrap();
                // Wait for the real worker result independently of the simulated server delay.
                return Ok(rx.recv_timeout(Duration::from_secs(5)).expect("tag worker never answered"));
            }
            *delay -= wait;
        }
        self.now += wait;
        Err(RecvTimeoutError::Timeout)
    }
}

// After the supplied answers, simulate silence. Return elapsed logical time for the assertion.
#[cfg(test)]
pub(in crate::backend::searchtags) fn test_with_delays<T>(delays: &[Duration], read: impl FnOnce() -> T) -> (T, Duration) {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_CLOCK.replace(None);
        }
    }
    let start = Instant::now();
    TEST_CLOCK.replace(Some(TestClock { now: start, delays: delays.iter().copied().collect() }));
    let _reset = Reset;
    let result = read();
    (result, now().duration_since(start))
}
