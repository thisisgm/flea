//! This window's running Taildrop sends, each its own process group, so closing the window or quitting ends them all.
use super::join::process::sender_args;
use crate::g2::device_rail::process::{Cancel, Event, Job, Runner, ThreadRunner};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A peer that sleeps mid-send never answers; a large file on a slow link still has hours.
const LONGEST: &str = "6h";

#[derive(Default)]
struct Running {
    stopped: bool,
    next: u64,
    jobs: Vec<(u64, Cancel)>,
}

/// Cloned onto each send's own thread; the window keeps the one that stops them.
#[derive(Clone, Default)]
pub(crate) struct Sends(Arc<Mutex<Running>>);

impl Sends {
    fn running(&self) -> MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Blocking until the send ends, which a large file makes minutes; false once the window has gone.
    pub(super) fn send(&self, argv: &[String]) -> bool {
        sender_args(argv).is_ok_and(|args| self.run(bounded(args, LONGEST)))
    }

    fn run(&self, job: Job) -> bool {
        let (id, handle) = {
            let mut running = self.running();
            if running.stopped {
                return false;
            }
            let handle = ThreadRunner.start(job);
            running.next += 1;
            let id = running.next;
            running.jobs.push((id, handle.cancel()));
            (id, handle)
        };
        let sent = loop {
            match handle.events.recv_blocking() {
                Ok(Event::Started) => {}
                Ok(Event::Exited(outcome)) => break outcome.code == 0,
                Err(_) => break false,
            }
        };
        self.running().jobs.retain(|(held, _)| *held != id);
        sent
    }

    #[cfg(test)]
    pub(crate) fn stopped(&self) -> bool {
        self.running().stopped
    }

    /// Ends every send and refuses a later one, without waiting for any.
    pub(crate) fn stop(&self) {
        let mut running = self.running();
        running.stopped = true;
        for (_, send) in running.jobs.drain(..) {
            send.kill();
        }
    }
}

fn bounded(args: Vec<std::ffi::OsString>, longest: &str) -> Job {
    Job {
        native_args: args,
        ..Job::plain(&["timeout", "--kill-after=5s", longest])
    }
}

#[cfg(test)]
#[path = "sends_tests.rs"]
mod tests;
