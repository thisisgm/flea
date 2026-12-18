// The thread that turns the columns' peek watch descriptor into events, and ends when its owner says so.
use crate::backend::events::Event;
use crate::backend::events::Sender;
use crate::backend::inotifyburst::each_event;
use crate::backend::watch::{classify_burst, BUF, COALESCE, IN_IGNORED, IN_UNMOUNT};
use std::ffi::{c_int, c_void};
use std::io;
use std::thread::{self, JoinHandle};

// poll(2) struct pollfd, whose three fields are int, short, short in that order.
#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}
// poll(2) POLLIN, and a negative descriptor is skipped, which is how a pause waits on the stop descriptor alone.
const POLLIN: i16 = 1;
// poll(2) fails with EINTR when a signal lands mid-wait, which is a retry.
const EINTR: i32 = 4;
// Two descriptors: the watch's own and the owner's stop.
const POLL_BOTH: usize = 2;
// Forever, for a wait that only an event or a stop ends.
pub(crate) const POLL_FOREVER: c_int = -1;
// A descriptor poll skips, so a pause listens to the stop descriptor alone.
pub(crate) const SKIPPED: c_int = -1;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn inotify_init1(flags: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}
// IN_CLOEXEC is O_CLOEXEC, so no thumbnailer child inherits this descriptor.
const IN_CLOEXEC: c_int = 0x0008_0000;
// EFD_CLOEXEC is the same bit, and an eventfd read by poll alone never needs the counter drained.
const EFD_CLOEXEC: c_int = 0x0008_0000;
// An eventfd is written an 8 byte counter, and any nonzero one makes it readable.
const STOP_TICKET: u64 = 1;

// One inotify descriptor and the thread reading it; the peek watch and the repository watch each own one.
pub(crate) struct Pump {
    pub(crate) fd: c_int,
    // Written once on drop, so the pump thread wakes from its poll and ends before the descriptor closes.
    stop: c_int,
    pumper: Option<JoinHandle<()>>,
}

impl Pump {
    // The body gets the watch descriptor and the stop descriptor; a box with no inotify gets no thread.
    pub(crate) fn start(body: impl FnOnce(c_int, c_int) + Send + 'static) -> Self {
        let fd = unsafe { inotify_init1(IN_CLOEXEC) };
        let stop = if fd >= 0 {
            unsafe { eventfd(0, EFD_CLOEXEC) }
        } else {
            -1
        };
        if fd >= 0 && stop < 0 {
            unsafe { close(fd) };
        }
        if stop < 0 {
            return Pump {
                fd: -1,
                stop: -1,
                pumper: None,
            };
        }
        let pumper = Some(thread::spawn(move || body(fd, stop)));
        Pump { fd, stop, pumper }
    }
}

// The pump is joined before either descriptor closes, so a closed number is never read by a thread still running.
impl Drop for Pump {
    fn drop(&mut self) {
        if let Some(pumper) = self.pumper.take() {
            unsafe {
                write(
                    self.stop,
                    (&STOP_TICKET as *const u64).cast(),
                    std::mem::size_of::<u64>(),
                )
            };
            let _ = pumper.join();
        }
        for fd in [self.fd, self.stop] {
            if fd >= 0 {
                unsafe { close(fd) };
            }
        }
    }
}

// What a wait ended for: the watch has events, its owner asked it to stop, or the pause ran out.
#[derive(PartialEq)]
pub(crate) enum Wake {
    Ready,
    Stop,
    Timeout,
}

pub(crate) fn wait(fd: c_int, stop: c_int, timeout_ms: c_int) -> Wake {
    let mut fds = [
        PollFd {
            fd,
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: stop,
            events: POLLIN,
            revents: 0,
        },
    ];
    loop {
        let n = unsafe { poll(fds.as_mut_ptr(), POLL_BOTH, timeout_ms) };
        if n < 0 && io::Error::last_os_error().raw_os_error() == Some(EINTR) {
            continue;
        }
        // Anything but a quiet stop descriptor ends the pump, a failed poll included.
        return if n == 0 {
            Wake::Timeout
        } else if n < 0 || fds[1].revents != 0 {
            Wake::Stop
        } else {
            Wake::Ready
        };
    }
}

// Sample input: IN_CREATE on wd 3, IN_IGNORED on wd 7 twice and IN_UNMOUNT on wd 8 answers [7, 8], the watches the kernel dropped.
fn dropped_in(buf: &[u8]) -> Vec<i32> {
    let mut dropped: Vec<i32> = Vec::new();
    each_event(buf, |wd, mask| {
        if mask & (IN_IGNORED | IN_UNMOUNT) != 0 && !dropped.contains(&wd) {
            dropped.push(wd);
        }
    });
    dropped
}

// One read of the queued events: Some(0) is a signal to retry, None the descriptor ending or failing.
pub(crate) fn read_burst(fd: c_int, buf: &mut [u8]) -> Option<usize> {
    let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
    if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
        return Some(0);
    }
    (n > 0).then_some(n as usize)
}

// A burst names each changed directory once, then each one the kernel dropped, so a column re-asks before its watch is forgotten.
pub(crate) fn pump(fd: c_int, tx: Sender<Event>, stop: c_int) {
    let mut buf = [0u8; BUF];
    while wait(fd, stop, POLL_FOREVER) == Wake::Ready {
        let n = match read_burst(fd, &mut buf) {
            Some(0) => continue,
            Some(n) => n,
            None => return,
        };
        let burst = &buf[..n];
        // An unmounted or deleted column re-asks, so classify_burst's unmounted and vanished watches are named changed too.
        let (mut changed, unmounted, vanished) = classify_burst(burst);
        changed.extend(unmounted.into_iter().chain(vanished));
        let events = changed
            .into_iter()
            .map(Event::PeekChanged)
            .chain(dropped_in(burst).into_iter().map(Event::PeekGone));
        for event in events {
            if tx.send(event).is_err() {
                return;
            }
        }
        // One burst says one thing to a client that re-asks it all, so the pause also ends the moment its owner stops it.
        if wait(SKIPPED, stop, COALESCE.as_millis() as c_int) == Wake::Stop {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sample input: wd 3 IN_CREATE, wd 7 IN_IGNORED twice, wd 8 IN_UNMOUNT, each with no name.
    #[test]
    fn a_burst_names_each_watch_the_kernel_dropped_once() {
        let mut buf = Vec::new();
        for (wd, mask) in [
            (3i32, 0x100u32),
            (7, IN_IGNORED),
            (7, IN_IGNORED),
            (8, IN_UNMOUNT),
        ] {
            buf.extend_from_slice(&crate::backend::inotifyburst::event(wd, mask, &[]));
        }
        assert_eq!(dropped_in(&buf), vec![7, 8]);
    }

    unsafe extern "C" {
        fn pipe(fds: *mut c_int) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }
    // IN_DELETE_SELF is private to the listed folder's watch; the kernel's value is 0x400.
    const IN_DELETE_SELF_BITS: u32 = 0x400;

    // The pump reads any descriptor, so one burst of synthetic events through a pipe is what the kernel would have queued; the pipe closing ends the pump.
    // Sample input: wd 7 IN_UNMOUNT then IN_IGNORED with no name answers [("changed", 7), ("gone", 7)].
    fn events_for(burst: &[(i32, u32)]) -> Vec<(&'static str, i32)> {
        let mut ends = [0 as c_int; 2];
        assert_eq!(unsafe { pipe(ends.as_mut_ptr()) }, 0);
        let mut bytes = Vec::new();
        for (wd, mask) in burst {
            bytes.extend_from_slice(&crate::backend::inotifyburst::event(*wd, *mask, &[]));
        }
        assert_eq!(
            unsafe { write(ends[1], bytes.as_ptr().cast(), bytes.len()) },
            bytes.len() as isize
        );
        unsafe { close(ends[1]) };
        let (tx, rx) = crate::backend::events::channel();
        pump(ends[0], tx, SKIPPED);
        unsafe { close(ends[0]) };
        rx.try_iter()
            .map(|event| match event {
                Event::PeekChanged(wd) => ("changed", wd),
                Event::PeekGone(wd) => ("gone", wd),
                _ => ("other", -1),
            })
            .collect()
    }

    // An unmounted column must re-ask and draw the truth, so its last changed line goes out before the watch is forgotten.
    #[test]
    fn an_unmounted_peeked_directory_sends_its_changed_line_before_it_is_forgotten() {
        assert_eq!(
            events_for(&[(7, IN_UNMOUNT), (7, IN_IGNORED)]),
            vec![("changed", 7), ("gone", 7)]
        );
    }

    #[test]
    fn a_deleted_peeked_directory_sends_its_changed_line_before_it_is_forgotten() {
        assert_eq!(
            events_for(&[(7, IN_DELETE_SELF_BITS), (7, IN_IGNORED)]),
            vec![("changed", 7), ("gone", 7)]
        );
    }
}
