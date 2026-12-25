// Owns the listing watch inotify instance, its stop eventfd, and the reader thread draining it.
use super::{Burst, BUF, COALESCE};
use crate::backend::events::{Event, Sender};
use std::ffi::{c_int, c_void};
use std::io;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

// Half a megabyte of events, about 16,000 of them, so a folder written without end is still answered every pause.
const BURST_READS: usize = 64;
const POLL_FOREVER: c_int = -1;
const SKIPPED: c_int = -1;

// Holds a leased WatchPump so detached listing workers keep its inotify descriptor open until exit.
pub(crate) enum WatchLease {
    Pump(Arc<WatchPump>),
    #[cfg(test)]
    Raw(c_int),
}

impl WatchLease {
    pub(crate) fn from_pump(pump: Arc<WatchPump>) -> Self {
        Self::Pump(pump)
    }

    #[cfg(test)]
    pub(crate) fn raw(fd: c_int) -> Self {
        Self::Raw(fd)
    }

    pub(crate) fn raw_fd(&self) -> c_int {
        match self {
            Self::Pump(pump) => pump.raw_fd(),
            #[cfg(test)]
            Self::Raw(fd) => *fd,
        }
    }
}

// One inotify descriptor, a level-triggered stop eventfd, and the thread reading events until dropped.
pub(crate) struct WatchPump {
    fd: c_int,
    stop: c_int,
    pumper: Option<JoinHandle<()>>,
}

impl WatchPump {
    fn inert() -> Self {
        WatchPump {
            fd: -1,
            stop: -1,
            pumper: None,
        }
    }

    // Starts the non-blocking inotify instance and reader thread; a box without inotify stays inert and says so once.
    pub(super) fn start(tx: Sender<Event>) -> Self {
        // SAFETY: inotify_init1 takes flag bits only and returns a new owned descriptor or -1.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if fd < 0 {
            eprintln!(
                "flea: the open folder will not follow outside changes, inotify is unavailable"
            );
            return Self::inert();
        }
        // SAFETY: eventfd(0, ...) creates a new owned eventfd or returns -1.
        let stop = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if stop < 0 {
            // SAFETY: fd was just opened by inotify_init1 and has no other owner.
            unsafe { libc::close(fd) };
            eprintln!(
                "flea: the open folder will not follow outside changes, inotify is unavailable"
            );
            return Self::inert();
        }
        match thread::Builder::new().spawn(move || pump(fd, stop, tx)) {
            Ok(pumper) => WatchPump {
                fd,
                stop,
                pumper: Some(pumper),
            },
            Err(_) => {
                // SAFETY: spawn failed so no reader thread exists; both descriptors are owned here.
                unsafe {
                    libc::close(fd);
                    libc::close(stop);
                }
                eprintln!(
                    "flea: the open folder will not follow outside changes, inotify is unavailable"
                );
                Self::inert()
            }
        }
    }

    pub(crate) fn raw_fd(&self) -> c_int {
        self.fd
    }

    #[cfg(test)]
    pub(super) fn from_raw_fd(fd: c_int) -> Self {
        WatchPump {
            fd,
            stop: -1,
            pumper: None,
        }
    }
}

// Signals stop and joins the reader thread before closing either descriptor, avoiding fd-reuse races on read/poll.
impl Drop for WatchPump {
    fn drop(&mut self) {
        if let Some(pumper) = self.pumper.take() {
            if self.stop >= 0 {
                let ticket: u64 = 1;
                loop {
                    // SAFETY: self.stop is an owned eventfd and ticket is a valid 8-byte buffer.
                    let written = unsafe {
                        libc::write(
                            self.stop,
                            (&ticket as *const u64).cast::<c_void>(),
                            std::mem::size_of::<u64>(),
                        )
                    };
                    if written >= 0 || io::Error::last_os_error().raw_os_error() != Some(libc::EINTR)
                    {
                        break;
                    }
                }
            }
            let _ = pumper.join();
        }
        for fd in [self.fd, self.stop] {
            if fd >= 0 {
                // SAFETY: the reader thread has exited (or never started), so this WatchPump owns fd exclusively.
                unsafe { libc::close(fd) };
            }
        }
    }
}

#[derive(PartialEq, Eq)]
enum Wake {
    Ready,
    Stop,
    Timeout,
}

fn wait(fd: c_int, stop: c_int, timeout_ms: c_int) -> Wake {
    let mut fds = [
        libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: stop,
            events: libc::POLLIN,
            revents: 0,
        },
    ];
    loop {
        // SAFETY: fds points to two valid pollfd entries for the duration of poll.
        let n = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if n < 0 {
            if io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Wake::Stop;
        }
        if n == 0 {
            return Wake::Timeout;
        }
        if fds[1].revents != 0 {
            return Wake::Stop;
        }
        if fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
            && fds[0].revents & libc::POLLIN == 0
        {
            return Wake::Stop;
        }
        return Wake::Ready;
    }
}

enum Read {
    Bytes(usize),
    Again,
    End,
}

fn read_once(fd: c_int, buf: &mut [u8]) -> Read {
    // SAFETY: buf is valid for buf.len() writable bytes and fd stays open until this thread joins.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
    if n > 0 {
        return Read::Bytes(n as usize);
    }
    if n == 0 {
        return Read::End;
    }
    let failure = io::Error::last_os_error();
    if matches!(
        failure.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
    ) {
        return Read::Again;
    }
    eprintln!(
        "flea: the open folder stopped following outside changes, the inotify read failed: {}",
        failure
    );
    Read::End
}

// Sample input: wd 1, mask 0x00000100, cookie 0, len 16, then "NEWFILE.txt\0\0\0\0\0".
fn pump(fd: c_int, stop: c_int, tx: Sender<Event>) {
    let mut buf = [0u8; BUF];
    loop {
        match wait(fd, stop, POLL_FOREVER) {
            Wake::Ready => {}
            Wake::Stop | Wake::Timeout => return,
        }
        let first = match read_once(fd, &mut buf) {
            Read::Bytes(n) => n,
            Read::Again => continue,
            Read::End => return,
        };
        let mut burst = Burst::default();
        burst.add(&buf[..first]);
        let mut ended = false;
        // A copy into the folder queues many buffers during the pause below, and one answer covers them all.
        for _ in 1..BURST_READS {
            match wait(fd, stop, 0) {
                Wake::Ready => {}
                Wake::Stop => return,
                Wake::Timeout => break,
            }
            match read_once(fd, &mut buf) {
                Read::Bytes(more) => burst.add(&buf[..more]),
                Read::Again => break,
                Read::End => {
                    ended = true;
                    break;
                }
            }
        }
        let (changed, unmounted, vanished) = burst.settled();
        let events = changed
            .into_iter()
            .map(Event::Changed)
            .chain(unmounted.into_iter().map(Event::Unmounted))
            .chain(vanished.into_iter().map(Event::Vanished));
        for event in events {
            if tx.send(event).is_err() {
                return;
            }
        }
        if ended {
            return;
        }
        // Coalesce rapid writes, but exit immediately if WatchPump drops during the pause.
        if wait(SKIPPED, stop, COALESCE.as_millis() as c_int) == Wake::Stop {
            return;
        }
    }
}
