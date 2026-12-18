// A session's stop flag with a bell fd, so a pipe wait ends the moment the owner stops it.
use crate::forkjail::{PollFd, POLLIN};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// Only when the bell could not be made does a wait wake to look at the flag.
const NO_BELL_SLICE: Duration = Duration::from_millis(50);

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
}

pub(super) struct Stop {
    flag: AtomicBool,
    bell: Option<(UnixStream, UnixStream)>,
}

impl Stop {
    pub(super) fn new() -> Self {
        let bell = UnixStream::pair()
            .ok()
            .filter(|(ring, _)| ring.set_nonblocking(true).is_ok());
        Self {
            flag: AtomicBool::new(false),
            bell,
        }
    }

    pub(super) fn set(&self) -> bool {
        let was = self.flag.swap(true, Ordering::AcqRel);
        if let Some((ring, _)) = &self.bell {
            // A full bell already wakes every waiter, so a refused byte is fine.
            let _ = (&*ring).write(&[1]);
        }
        was
    }

    pub(super) fn is_set(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    // Sleeps until fd shows `events`, the deadline passes or the flag is set.
    pub(super) fn wait(&self, fd: i32, events: i16, deadline: Instant) {
        let left = deadline.saturating_duration_since(Instant::now());
        let left = match self.bell {
            Some(_) => left,
            None => left.min(NO_BELL_SLICE),
        };
        let millis = i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX);
        let mut fds = [
            PollFd {
                fd,
                events,
                revents: 0,
            },
            PollFd {
                fd: self.bell.as_ref().map_or(-1, |(_, ear)| ear.as_raw_fd()),
                events: POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: fds is a live array of two pollfd records; a negative fd is ignored by poll(2).
        unsafe { poll(fds.as_mut_ptr(), fds.len(), millis) };
    }
}
