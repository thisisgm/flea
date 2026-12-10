//! A Linux Trash watch with an indefinite idle poll and one scan per settled burst.
use super::SETTLE_MS;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod fd;
mod roots;

use roots::{Change, Scan, Watches};

/// Wakes a running Trash watch so its owner can join the worker.
pub struct Stop(Arc<OwnedFd>);

/// Outcome of waiting for the next settled Trash change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Count(u64),
    Handover,
    Stopped,
}

impl Stop {
    pub fn wake(&self) {
        fd::signal(&self.0);
    }
}

pub struct Watch {
    home: PathBuf,
    mounts: File,
    stop: Arc<OwnedFd>,
    current: Scan,
}

impl Watch {
    /// Arm watches before reading the initial count so changes during startup are queued.
    pub fn open(home: PathBuf, mut mounts: File) -> io::Result<(Self, Stop, u64)> {
        let stop = Arc::new(fd::event()?);
        let current = Self::scan(&home, &mut mounts)?;
        let count = current.count();
        let wake = Stop(Arc::clone(&stop));
        Ok((
            Self {
                home,
                mounts,
                stop,
                current,
            },
            wake,
            count,
        ))
    }

    fn scan(home: &std::path::Path, mounts: &mut File) -> io::Result<Scan> {
        mounts.seek(SeekFrom::Start(0))?;
        let mut body = String::new();
        mounts.read_to_string(&mut body)?;
        Watches::new()?.scan(home, &body)
    }

    fn needs_handover(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::Unsupported || error.raw_os_error() == Some(fd::ELOOP)
    }

    /// Wait for a settled change, a GIO handover, or for the owner to stop the watch.
    pub fn next_count(&mut self) -> io::Result<Next> {
        let mut deadline = None;
        let mut pending = Change::None;
        loop {
            let [events, stop, mounts] =
                fd::ready(&self.current.watches.fd, &self.stop, &self.mounts, deadline)?;
            if stop != 0 {
                return Ok(Next::Stopped);
            }
            if (events | mounts) & (fd::POLLNVAL | fd::POLLHUP) != 0 || events & fd::POLLERR != 0 {
                return Err(io::Error::other("Trash watch descriptor closed"));
            }
            let mut change = if events & fd::POLLIN != 0 {
                self.current.watches.read()?
            } else {
                Change::None
            };
            if mounts != 0 {
                change = change.max(Change::Scan);
            }
            if change != Change::None {
                pending = pending.max(change);
                deadline = Some(Instant::now() + Duration::from_millis(SETTLE_MS));
            } else if deadline.is_some_and(|at| Instant::now() >= at) {
                // Install the replacement before dropping the old inotify descriptor, including after overflow.
                let next = match Self::scan(&self.home, &mut self.mounts) {
                    Ok(next) => next,
                    Err(error) if Self::needs_handover(&error) => return Ok(Next::Handover),
                    Err(error) => return Err(error),
                };
                let changed =
                    pending == Change::Invalidate || next.contents != self.current.contents;
                self.current = next;
                if changed {
                    return Ok(Next::Count(self.current.count()));
                }
                deadline = None;
                pending = Change::None;
            }
        }
    }
}
