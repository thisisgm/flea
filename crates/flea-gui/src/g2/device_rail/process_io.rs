//! Nonblocking output with event-driven waits and a final snapshot of both streams.
use super::input::{nonblocking, Input};
use super::OUTPUT_CAP;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::thread;
use std::time::Duration;

// Only a wait that cannot see an exit or a kill wakes on its own, this often.
const WAIT: Duration = Duration::from_millis(5);

/// The most one read takes from a pipe.
const CHUNK: usize = 8192;

pub(super) fn pipes(child: &mut Child) -> io::Result<[Pipe; 2]> {
    Ok([
        Pipe::new(child.stdout.take())?,
        Pipe::new(child.stderr.take())?,
    ])
}

/// One output pipe of a job and what it printed, kept up to OUTPUT_CAP.
pub(super) struct Pipe {
    file: Option<File>,
    kept: Vec<u8>,
}

impl Pipe {
    fn new(stream: Option<impl Into<OwnedFd>>) -> io::Result<Self> {
        let file = stream.map(|stream| File::from(stream.into()));
        if let Some(file) = &file {
            nonblocking(file)?;
        }
        Ok(Self {
            file,
            kept: Vec::new(),
        })
    }

    pub(super) fn open(&self) -> bool {
        self.file.is_some()
    }

    /// Reads one bounded chunk; EOF or a permanent read error closes the pipe.
    fn read(&mut self, limit: usize) -> usize {
        let Some(file) = self.file.as_mut() else {
            return 0;
        };
        let mut chunk = [0u8; CHUNK];
        match file.read(&mut chunk[..limit.min(CHUNK)]) {
            Ok(n) if n > 0 => {
                let room = OUTPUT_CAP.saturating_sub(self.kept.len());
                self.kept.extend_from_slice(&chunk[..n.min(room)]);
                n
            }
            Err(error)
                if matches!(error.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock) =>
            {
                0
            }
            _ => {
                self.file = None;
                0
            }
        }
    }

    fn buffered(&self) -> usize {
        const FIONREAD: std::ffi::c_ulong = 0x541b;
        let Some(file) = &self.file else {
            return 0;
        };
        let mut available = 0i32;
        // SAFETY: the borrowed fd stays open; FIONREAD writes one int into the live buffer.
        let rc = unsafe { ioctl(file.as_raw_fd(), FIONREAD, &mut available as *mut i32) };
        let available = if rc < 0 {
            OUTPUT_CAP
        } else {
            usize::try_from(available).unwrap_or_default()
        };
        available.min(OUTPUT_CAP.saturating_sub(self.kept.len()))
    }

    pub(super) fn into_text(self) -> String {
        String::from_utf8_lossy(&self.kept).into_owned()
    }
}

/// Snapshot both budgets first, so a continuous producer cannot replenish either one.
pub(super) fn drain_buffered(pipes: &mut [Pipe; 2]) {
    let budgets = pipes.each_ref().map(Pipe::buffered);
    for (pipe, mut remaining) in pipes.iter_mut().zip(budgets) {
        while remaining > 0 {
            let read = pipe.read(remaining);
            if read == 0 {
                break;
            }
            remaining -= read;
        }
    }
}

/// Wakes the job's runner the moment a kill or a withheld input is asked for.
pub(in super::super) struct Bell(Option<(UnixStream, UnixStream)>);

impl Default for Bell {
    fn default() -> Self {
        let quiet = |(ring, ear): &(UnixStream, UnixStream)| {
            ring.set_nonblocking(true).is_ok() && ear.set_nonblocking(true).is_ok()
        };
        Self(UnixStream::pair().ok().filter(quiet))
    }
}

impl Bell {
    pub(super) fn ring(&self) {
        if let Some((ring, _)) = &self.0 {
            // A full bell already wakes the runner, so a refused byte is fine.
            let _ = (&*ring).write(&[1]);
        }
    }

    fn fd(&self) -> i32 {
        self.0.as_ref().map_or(-1, |(_, ear)| ear.as_raw_fd())
    }

    fn hush(&self) {
        if let Some((_, ear)) = &self.0 {
            let mut sink = [0u8; 64];
            while matches!((&*ear).read(&mut sink), Ok(n) if n > 0) {}
        }
    }
}

/// The child's pidfd, readable once it exits; None on a kernel without pidfd_open.
pub(super) fn pidfd(pid: u32) -> Option<OwnedFd> {
    const SYS_PIDFD_OPEN: std::ffi::c_long = 434;
    let pid = std::ffi::c_long::from(i32::try_from(pid).ok()?);
    let flags: std::ffi::c_long = 0;
    // SAFETY: pidfd_open takes a pid and zero flags and returns a new fd or -1.
    let fd = unsafe { syscall(SYS_PIDFD_OPEN, pid, flags) };
    let fd = i32::try_from(fd).ok().filter(|fd| *fd >= 0)?;
    // SAFETY: a non-negative return is a fresh fd that only this value owns.
    Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
    fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    fn syscall(number: std::ffi::c_long, ...) -> std::ffi::c_long;
}

const POLLIN: i16 = 1;
const POLLOUT: i16 = 4;

/// Sleeps until output, stdin room, `exit`, the bell or `left`, then advances each ready stream by one chunk.
pub(super) fn read_ready(
    pipes: &mut [Pipe; 2],
    input: &mut Option<Input>,
    exit: Option<&OwnedFd>,
    bell: &Bell,
    left: Option<Duration>,
) {
    // poll(2) skips a record whose fd is negative, keeping closed pipes in place.
    let [out, err] = pipes.each_ref().map(|pipe| PollFd {
        fd: pipe.file.as_ref().map_or(-1, |file| file.as_raw_fd()),
        events: POLLIN,
        revents: 0,
    });
    let mut fds = [
        out,
        err,
        PollFd {
            fd: input.as_ref().map_or(-1, Input::fd),
            events: POLLOUT,
            revents: 0,
        },
        PollFd {
            fd: exit.map_or(-1, AsRawFd::as_raw_fd),
            events: POLLIN,
            revents: 0,
        },
        PollFd {
            fd: bell.fd(),
            events: POLLIN,
            revents: 0,
        },
    ];
    let blind = bell.fd() < 0 || (left.is_none() && exit.is_none());
    let left = if blind {
        Some(left.map_or(WAIT, |left| left.min(WAIT)))
    } else {
        left
    };
    let millis = left.map_or(-1, |left| {
        i32::try_from(left.as_micros().div_ceil(1000)).unwrap_or(i32::MAX)
    });
    // SAFETY: fds is a live array; each open fd stays owned by its pipe, the child or the bell for the call.
    let ready = unsafe { poll(fds.as_mut_ptr(), fds.len(), millis) };
    if ready < 0 {
        if io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            thread::sleep(WAIT);
        }
        return;
    }
    if fds[4].revents != 0 {
        bell.hush();
    }
    if fds[2].revents != 0 && input.as_mut().is_some_and(Input::write) {
        *input = None;
    }
    for (pipe, fd) in pipes.iter_mut().zip(fds.into_iter().take(2)) {
        if fd.revents != 0 {
            pipe.read(CHUNK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::net::{UnixDatagram, UnixStream};

    fn quiet() -> (UnixStream, [Pipe; 2]) {
        let (out, writer) = UnixStream::pair().unwrap();
        (
            writer,
            [
                Pipe::new(Some(out)).unwrap(),
                Pipe::new(None::<OwnedFd>).unwrap(),
            ],
        )
    }

    #[test]
    fn a_quiet_wait_sleeps_through_its_drain_window_in_one_poll() {
        let (_writer, mut pipes) = quiet();
        let started = std::time::Instant::now();
        let left = Some(Duration::from_millis(150));
        read_ready(&mut pipes, &mut None, None, &Bell::default(), left);
        assert!(started.elapsed() >= Duration::from_millis(150));
    }

    #[test]
    fn a_wait_on_a_live_child_ends_at_its_exit_or_at_once_on_the_bell() {
        let (_writer, mut pipes) = quiet();
        let mut child = std::process::Command::new("sleep")
            .arg("0.3")
            .spawn()
            .unwrap();
        let exit = pidfd(child.id()).expect("pidfd_open");
        let started = std::time::Instant::now();
        read_ready(&mut pipes, &mut None, Some(&exit), &Bell::default(), None);
        assert!(
            started.elapsed() >= Duration::from_millis(250),
            "slept until the exit"
        );
        child.wait().unwrap();
        let mut held = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let exit = pidfd(held.id()).expect("pidfd_open");
        let bell = std::sync::Arc::new(Bell::default());
        let ringer = bell.clone();
        let ring = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            ringer.ring();
        });
        let started = std::time::Instant::now();
        read_ready(&mut pipes, &mut None, Some(&exit), &bell, None);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the bell ended the wait"
        );
        ring.join().unwrap();
        held.kill().unwrap();
        held.wait().unwrap();
    }

    #[test]
    fn sol_pl1_drain_final_snapshot_keeps_both_already_buffered_streams() {
        let (out, mut out_writer) = UnixStream::pair().unwrap();
        let (err, mut err_writer) = UnixStream::pair().unwrap();
        out_writer.write_all(&vec![b'o'; 32768]).unwrap();
        err_writer.write_all(&vec![b'e'; 32768]).unwrap();
        let mut pipes = [Pipe::new(Some(out)).unwrap(), Pipe::new(Some(err)).unwrap()];
        drain_buffered(&mut pipes);
        let [out, err] = pipes.map(Pipe::into_text);
        assert_eq!(out, "o".repeat(32768));
        assert_eq!(err, "e".repeat(32768));
    }

    #[test]
    fn sol_pl1_drain_final_snapshot_respects_remaining_capture_capacity() {
        let (out, mut writer) = UnixStream::pair().unwrap();
        writer.write_all(b"buffered past the cap").unwrap();
        let mut out = Pipe::new(Some(out)).unwrap();
        out.kept = vec![b'o'; OUTPUT_CAP - 3];
        let err = Pipe::new(None::<OwnedFd>).unwrap();
        let mut pipes = [out, err];
        drain_buffered(&mut pipes);
        assert_eq!(pipes[0].kept.len(), OUTPUT_CAP);
        assert_eq!(&pipes[0].kept[OUTPUT_CAP - 3..], b"buf");
        assert!(pipes[1].kept.is_empty());
        // One read, never read_to_end, since another test's fork can hold this writer open and EOF may never come.
        let mut unread = [0u8; CHUNK];
        let mut rest = pipes[0].file.take().unwrap();
        let read = rest.read(&mut unread).unwrap();
        assert_eq!(&unread[..read], b"fered past the cap");
    }

    #[test]
    fn sol_pl1_drain_final_snapshot_reads_only_what_fionread_reported() {
        // FIONREAD counts all of a stream but only a datagram socket's first datagram, sized to fill one read.
        let (out, writer) = UnixDatagram::pair().unwrap();
        writer.send(&[b'f'; CHUNK]).unwrap();
        writer.send(b"second").unwrap();
        let (err, mut err_writer) = UnixStream::pair().unwrap();
        err_writer.write_all(&[b'e'; 2 * CHUNK]).unwrap();
        let mut pipes = [Pipe::new(Some(out)).unwrap(), Pipe::new(Some(err)).unwrap()];
        drain_buffered(&mut pipes);
        assert_eq!(pipes[0].kept, [b'f'; CHUNK]);
        assert_eq!(pipes[1].kept, [b'e'; 2 * CHUNK]);
    }
}
