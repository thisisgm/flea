// A session's stop flag with a bell fd, so a pipe wait ends the moment the owner stops it.
use crate::forkjail::{PollFd, POLLIN};
use std::io::{Read, Write};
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

    // Sleeps until child stdout or wake pipe is readable, left elapses (or indefinitely when None), or stop is set.
    pub(super) fn wait_idle(
        &self,
        child_fd: i32,
        wake_fd: i32,
        left: Option<Duration>,
    ) -> (bool, bool) {
        let can_block = self.bell.is_some() && wake_fd >= 0;
        let millis = match (left, can_block) {
            (Some(d), true) => i32::try_from(d.as_micros().div_ceil(1000)).unwrap_or(i32::MAX),
            (Some(d), false) => {
                i32::try_from(d.min(NO_BELL_SLICE).as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
            }
            (None, true) => -1,
            (None, false) => {
                i32::try_from(NO_BELL_SLICE.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
            }
        };
        let mut fds = [
            PollFd {
                fd: child_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: wake_fd,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: self.bell.as_ref().map_or(-1, |(_, ear)| ear.as_raw_fd()),
                events: POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: fds is a live array of three pollfd records; negative fds are ignored by poll(2).
        unsafe { poll(fds.as_mut_ptr(), fds.len(), millis) };
        (fds[0].revents != 0, fds[1].revents != 0)
    }
}

pub(super) struct WakeBell {
    pair: Option<(UnixStream, UnixStream)>,
}

impl WakeBell {
    pub(super) fn new() -> Self {
        let pair = UnixStream::pair().ok().filter(|(ring, ear)| {
            ring.set_nonblocking(true).is_ok() && ear.set_nonblocking(true).is_ok()
        });
        Self { pair }
    }

    pub(super) fn ring(&self) {
        if let Some((ring, _)) = &self.pair {
            let _ = (&*ring).write(&[1]);
        }
    }

    pub(super) fn drain(&self) {
        if let Some((_, ear)) = &self.pair {
            let mut buf = [0u8; 64];
            while (&*ear).read(&mut buf).is_ok_and(|n| n > 0) {}
        }
    }

    pub(super) fn read_fd(&self) -> i32 {
        self.pair.as_ref().map_or(-1, |(_, ear)| ear.as_raw_fd())
    }
}
