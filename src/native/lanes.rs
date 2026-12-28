//! Named worker threads that start on first use and run their jobs in order. The request loop hands slow
//! work to a lane, so a long copy or a sleeping disk never holds up a listing.
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

type Job = Box<dyn FnOnce() + Send>;

/// Idle lane threads retire after this long so inactive backends shed thread stacks and handles.
const IDLE_RETIRE: Duration = Duration::from_secs(30);

/// Jobs accepted and not finished, across every lane that shares it.
#[derive(Clone, Default)]
pub struct Pending(Arc<(Mutex<usize>, Condvar)>);

struct Ticket(Pending);

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut count = self.0 .0 .0.lock().unwrap_or_else(PoisonError::into_inner);
        *count -= 1;
        self.0 .0 .1.notify_all();
    }
}

impl Pending {
    fn ticket(&self) -> Ticket {
        *self.0 .0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ticket(self.clone())
    }

    /// Blocks until every accepted job has finished.
    pub fn drain(&self) {
        let mut count = self.0 .0.lock().unwrap_or_else(PoisonError::into_inner);
        while *count > 0 {
            count = self
                .0
                 .1
                .wait(count)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// `drain`, giving up after `bound`.
    pub fn drain_within(&self, bound: Duration) {
        let count = self.0 .0.lock().unwrap_or_else(PoisonError::into_inner);
        drop(
            self.0
                 .1
                .wait_timeout_while(count, bound, |count| *count > 0),
        );
    }
}

pub struct Lane {
    name: &'static str,
    pending: Pending,
    jobs: Option<Sender<Job>>,
}

impl Lane {
    pub fn new(name: &'static str, pending: Pending) -> Self {
        Self {
            name,
            pending,
            jobs: None,
        }
    }

    pub fn run(&mut self, job: impl FnOnce() + Send + 'static) {
        let ticket = self.pending.ticket();
        // A job that panics still returns its ticket, and the lane goes on to the next one.
        let job: Job = Box::new(move || {
            let _ticket = ticket;
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
        });
        let job = match &self.jobs {
            Some(jobs) => match jobs.send(job) {
                Ok(()) => return,
                Err(back) => back.0,
            },
            None => job,
        };
        let (jobs, queue) = channel::<Job>();
        let _ = jobs.send(job);
        let started = std::thread::Builder::new()
            .name(self.name.into())
            .spawn(move || {
                while let Ok(job) = queue.recv_timeout(IDLE_RETIRE) {
                    job();
                }
            });
        self.jobs = started.is_ok().then_some(jobs);
    }

    /// Leaves whatever is running to finish alone; the next job starts on a new thread.
    pub fn abandon(&mut self) {
        self.jobs = None;
    }
}
