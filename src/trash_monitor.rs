//! A Linux Trash watch with an indefinite idle poll and one scan per settled burst.
use crate::ui_logic_trash_browser::monitor::SETTLE_MS;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod fd;
mod roots;

use roots::{Change, Scan, Watches};

struct StopState {
    event: OwnedFd,
    stopped: AtomicBool,
}

/// Cancels a Trash scan and wakes a watch waiting for changes.
#[derive(Clone)]
pub struct Stop(Arc<StopState>);

#[derive(Debug)]
enum ScanError {
    Stopped,
    Io(io::Error),
}

impl From<io::Error> for ScanError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn check_stopped(stopped: &impl Fn() -> bool) -> Result<(), ScanError> {
    if stopped() {
        return Err(ScanError::Stopped);
    }
    Ok(())
}

/// Outcome of waiting for the next settled Trash change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Count(u64),
    Handover,
    Stopped,
}

impl Stop {
    pub fn new() -> io::Result<Self> {
        Ok(Self(Arc::new(StopState {
            event: fd::event()?,
            stopped: AtomicBool::new(false),
        })))
    }

    pub fn wake(&self) {
        self.0.stopped.store(true, Ordering::Release);
        fd::signal(&self.0.event);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Acquire)
    }
}

pub struct Watch {
    home: PathBuf,
    mounts: File,
    stop: Stop,
    current: Scan,
}

impl Watch {
    /// Arm watches before reading the initial count so changes during startup are queued.
    #[cfg(test)]
    pub fn open(home: PathBuf, mounts: File) -> io::Result<(Self, Stop, u64)> {
        let stop = Stop::new()?;
        let (watch, count) = Self::open_stoppable(home, mounts, stop.clone())?;
        Ok((watch, stop, count))
    }

    pub fn open_stoppable(home: PathBuf, mut mounts: File, stop: Stop) -> io::Result<(Self, u64)> {
        let current =
            Self::scan(&home, &mut mounts, &|| stop.is_stopped()).map_err(|error| match error {
                ScanError::Io(error) => error,
                ScanError::Stopped => io::Error::from(io::ErrorKind::Interrupted),
            })?;
        let count = current.count();
        Ok((
            Self {
                home,
                mounts,
                stop,
                current,
            },
            count,
        ))
    }

    fn scan(
        home: &Path,
        mounts: &mut File,
        stopped: &impl Fn() -> bool,
    ) -> Result<Scan, ScanError> {
        check_stopped(stopped)?;
        mounts.seek(SeekFrom::Start(0))?;
        let mut body = String::new();
        mounts.read_to_string(&mut body)?;
        Watches::new()?.scan(home, &body, stopped)
    }

    fn needs_handover(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::Unsupported || error.raw_os_error() == Some(fd::ELOOP)
    }

    /// Wait for a settled change, a GIO handover, or for the owner to stop the watch.
    pub fn next_count(&mut self) -> io::Result<Next> {
        let mut deadline = None;
        let mut pending = Change::None;
        while !self.stop.is_stopped() {
            let ready = fd::ready(
                &self.current.watches.fd,
                &self.stop.0.event,
                &self.mounts,
                deadline,
            );
            if self.stop.is_stopped() {
                return Ok(Next::Stopped);
            }
            let [events, stop, mounts] = ready?;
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
                let scan = Self::scan(&self.home, &mut self.mounts, &|| self.stop.is_stopped());
                if self.stop.is_stopped() {
                    return Ok(Next::Stopped);
                }
                let next = match scan {
                    Ok(next) => next,
                    Err(ScanError::Stopped) => return Ok(Next::Stopped),
                    Err(ScanError::Io(error)) if Self::needs_handover(&error) => {
                        return Ok(Next::Handover);
                    }
                    Err(ScanError::Io(error)) => return Err(error),
                };
                let changed =
                    pending == Change::Invalidate || next.contents != self.current.contents;
                self.current = next;
                if changed {
                    let count = self.current.count();
                    return Ok(if self.stop.is_stopped() {
                        Next::Stopped
                    } else {
                        Next::Count(count)
                    });
                }
                deadline = None;
                pending = Change::None;
            }
        }
        Ok(Next::Stopped)
    }
}
