use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
};

type Queue<T> = Arc<(Mutex<Option<VecDeque<(Option<&'static str>, T)>>>, Condvar)>;

pub(in crate::backend) struct Worker<T> {
    queue: Queue<T>,
    capacity: usize,
}

impl<T: Send + 'static> Worker<T> {
    pub(in crate::backend) fn start(capacity: usize, run: impl Fn(T) + Send + 'static) -> Self {
        let queue = Arc::new((Mutex::new(Some(VecDeque::new())), Condvar::new()));
        let inbox = Arc::clone(&queue);
        let started = std::thread::Builder::new().spawn(move || {
            let (pending, wake) = &*inbox;
            loop {
                let next = pending.lock().ok().and_then(|jobs| {
                    wake.wait_while(jobs, |jobs| jobs.as_ref().is_some_and(VecDeque::is_empty))
                        .ok()?
                        .as_mut()?
                        .pop_front()
                });
                let Some((_, job)) = next else { return };
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(job)));
            }
        });
        if started.is_err() {
            if let Ok(mut jobs) = queue.0.lock() {
                *jobs = None;
            }
        }
        Self { queue, capacity }
    }

    #[cfg(test)]
    pub(in crate::backend) fn unavailable(capacity: usize) -> Self {
        Self {
            queue: Arc::new((Mutex::new(None), Condvar::new())),
            capacity,
        }
    }

    /// Replace waiting work in the same slot; unslotted requests keep their queue order.
    pub(in crate::backend) fn submit(
        &self,
        slot: Option<&'static str>,
        job: T,
    ) -> Result<Option<T>, T> {
        let (pending, wake) = &*self.queue;
        let Ok(mut pending) = pending.lock() else {
            return Err(job);
        };
        let Some(jobs) = pending.as_mut() else {
            return Err(job);
        };
        let previous = slot
            .and_then(|slot| jobs.iter().position(|(queued, _)| *queued == Some(slot)))
            .and_then(|at| jobs.remove(at));
        if jobs.len() >= self.capacity {
            return Err(job);
        }
        jobs.push_back((slot, job));
        wake.notify_one();
        Ok(previous.map(|(_, job)| job))
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        let (pending, wake) = &*self.queue;
        if let Ok(mut jobs) = pending.lock() {
            *jobs = None;
            wake.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn a_panicking_job_leaves_the_worker_available() {
        let (send, receive) = mpsc::channel();
        let worker = Worker::start(2, move |job| {
            assert_ne!(job, 1, "fixture job panics");
            send.send(job).unwrap();
        });
        assert_eq!(worker.submit(None, 1), Ok(None));
        assert_eq!(worker.submit(None, 2), Ok(None));
        assert_eq!(receive.recv_timeout(Duration::from_secs(5)), Ok(2));
    }

    #[test]
    fn work_in_flight_keeps_independent_requests_and_only_the_latest_cursor_job() {
        let (started, arrivals) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let wait = Duration::from_secs(5);
        let worker = Worker::start(2, move |job| {
            started.send(job).unwrap();
            if job == 1 {
                blocked.recv_timeout(wait).unwrap();
            }
        });
        assert_eq!(worker.submit(Some("cursor"), 1), Ok(None));
        assert_eq!(arrivals.recv_timeout(wait), Ok(1));
        assert_eq!(worker.submit(Some("cursor"), 2), Ok(None));
        assert_eq!(worker.submit(None, 3), Ok(None));
        assert_eq!(worker.submit(Some("cursor"), 4), Ok(Some(2)));
        assert_eq!(worker.submit(None, 5), Err(5));
        release.send(()).unwrap();
        assert_eq!(arrivals.recv_timeout(wait), Ok(3));
        assert_eq!(arrivals.recv_timeout(wait), Ok(4));
        assert!(arrivals.try_recv().is_err());
    }
}
