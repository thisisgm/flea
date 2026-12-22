// The plugin host's threads: a few stay for the next request, and a burst of slow ones still starts each at once.
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

// A plugin may block for its whole deadline, so past these a thread runs one request and ends rather than queue behind it.
const KEPT: usize = 4;
// Quiet this long after work, the pages the answers used go back to the system once.
const TRIM_AFTER: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    queue: VecDeque<String>,
    threads: usize,
    idle: usize,
    untrimmed: bool,
    closed: bool,
}

struct Shared<F> {
    state: Mutex<State>,
    work: Condvar,
    run: F,
}

pub(super) struct Pool<F> {
    shared: Arc<Shared<F>>,
    handles: Vec<JoinHandle<()>>,
}

impl<F: Fn(String) + Send + Sync + 'static> Pool<F> {
    pub(super) fn new(run: F) -> Self {
        let shared = Shared {
            state: Mutex::default(),
            work: Condvar::new(),
            run,
        };
        Pool {
            shared: Arc::new(shared),
            handles: Vec::new(),
        }
    }

    // The caller bounds how many run at once; every line given here starts without waiting for another to end.
    pub(super) fn run(&mut self, line: String) {
        let mut state = self.shared.lock();
        state.queue.push_back(line);
        if state.idle >= state.queue.len() {
            self.shared.work.notify_one();
            return;
        }
        state.threads += 1;
        drop(state);
        let shared = self.shared.clone();
        self.handles.retain(|handle| !handle.is_finished());
        self.handles
            .push(std::thread::spawn(move || shared.serve()));
    }

    // Idle threads end now and busy ones once their request is answered.
    pub(super) fn close(self) -> Vec<JoinHandle<()>> {
        self.shared.lock().closed = true;
        self.shared.work.notify_all();
        self.handles
    }
}

impl<F: Fn(String)> Shared<F> {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self) {
        let mut state = self.lock();
        loop {
            if let Some(line) = state.queue.pop_front() {
                drop(state);
                let place = Place(self);
                (self.run)(line);
                drop(place);
                state = self.lock();
                state.untrimmed = true;
            } else if state.closed || state.threads > KEPT {
                state.threads -= 1;
                return;
            } else {
                state = self.rest(state);
            }
        }
    }

    // Waits for work, giving the heap back when the last busy thread has been quiet long enough.
    fn rest<'a>(&'a self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        state.idle += 1;
        if !state.untrimmed {
            state = self
                .work
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            state.idle -= 1;
            return state;
        }
        let waited = self.work.wait_timeout(state, TRIM_AFTER);
        let (mut state, timeout) = waited.unwrap_or_else(PoisonError::into_inner);
        let quiet = timeout.timed_out() && state.queue.is_empty() && state.idle == state.threads;
        state.idle -= 1;
        if quiet && std::mem::take(&mut state.untrimmed) {
            drop(state);
            crate::heap::give_back();
            state = self.lock();
        }
        state
    }
}

// A request that panics ends its thread, which then stops counting against the kept ones.
struct Place<'a, F>(&'a Shared<F>);

impl<F> Drop for Place<'_, F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .threads -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn one_request_at_a_time_keeps_one_thread_and_a_burst_starts_every_line() {
        let (sent, seen) = mpsc::channel();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let held = gate.clone();
        let mut pool = Pool::new(move |line: String| {
            sent.send((line.clone(), std::thread::current().id()))
                .unwrap();
            if line == "held" {
                let open = held
                    .1
                    .wait_timeout_while(held.0.lock().unwrap(), WAIT, |open| !*open)
                    .unwrap();
                assert!(!open.1.timed_out());
            }
        });
        let idle = |pool: &Pool<_>, want: usize| {
            let started = std::time::Instant::now();
            loop {
                let state = pool.shared.lock();
                if state.idle == want && state.threads == want {
                    return;
                }
                drop(state);
                assert!(started.elapsed() < WAIT, "never {want} idle");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let mut threads = Vec::new();
        for _ in 0..5 {
            pool.run("quick".into());
            threads.push(seen.recv_timeout(WAIT).unwrap().1);
            idle(&pool, 1);
        }
        threads.dedup();
        assert_eq!(
            threads.len(),
            1,
            "a later request reuses the waiting thread"
        );
        for _ in 0..12 {
            pool.run("held".into());
        }
        for _ in 0..12 {
            seen.recv_timeout(WAIT)
                .expect("no line waits behind a blocked one");
        }
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        idle(&pool, KEPT);
        assert!(pool.shared.lock().untrimmed);
        let started = std::time::Instant::now();
        while pool.shared.lock().untrimmed {
            assert!(
                started.elapsed() < WAIT,
                "a quiet pool gives its pages back"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        for handle in pool.close() {
            handle.join().unwrap();
        }
    }
    #[test]
    fn a_request_that_panics_gives_its_thread_back_to_the_count() {
        let (sent, seen) = mpsc::channel();
        let mut pool = Pool::new(move |line: String| {
            assert!(line != "broken", "the fixture request fails");
            sent.send(line).unwrap();
        });
        for _ in 0..=KEPT {
            pool.run("broken".into());
        }
        for handle in std::mem::take(&mut pool.handles) {
            handle.join().unwrap_err();
        }
        assert_eq!(pool.shared.lock().threads, 0);
        pool.run("next".into());
        assert_eq!(seen.recv_timeout(WAIT).unwrap(), "next");
        for handle in pool.close() {
            handle.join().unwrap();
        }
    }
}
