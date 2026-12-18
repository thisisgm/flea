// Captures a grouped child's stdout and exit under one monotonic deadline.
use crate::forkjail::{PollFd, POLLIN, SIGKILL};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::process::{Child, ChildStdout, ExitStatus};
use std::time::{Duration, Instant};

const POLLHUP: i16 = 0x10;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
}

// The caller must spawn the child with process_group(0) and piped stdout.
pub fn capture(
    mut child: Child,
    deadline: Instant,
    max_bytes: usize,
    buffer: &mut [u8],
) -> io::Result<(Vec<u8>, ExitStatus)> {
    // Wait for EOF first so the group leader stays unreaped while a descendant holds the pipe.
    let bytes = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("helper stdout was not piped"))
        .and_then(|mut stdout| read(&mut stdout, deadline, max_bytes, buffer));
    let result = bytes.and_then(|bytes| wait(&mut child, deadline).map(|status| (bytes, status)));
    if result.is_err() {
        let _ = crate::procsignal::signal_group(child.id() as i32, SIGKILL);
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn time_left(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

fn wait(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    const REAP_STEP: Duration = Duration::from_millis(1);
    loop {
        let left = time_left(deadline)?;
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(left.min(REAP_STEP));
    }
}

fn read(
    stdout: &mut ChildStdout,
    deadline: Instant,
    max_bytes: usize,
    buffer: &mut [u8],
) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut fd = PollFd {
        fd: stdout.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        let left = time_left(deadline)?;
        let timeout_ms = left.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32;
        // SAFETY: fd is one valid pollfd. This worker owns the only pipe reader.
        let ready = unsafe { poll(&mut fd, 1, timeout_ms) };
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if ready == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if fd.revents & (POLLIN | POLLHUP) == 0 {
            return Err(io::Error::other("helper stdout became unreadable"));
        }
        let remaining = max_bytes - output.len();
        let read_limit = buffer.len().min(remaining.saturating_add(1));
        match stdout.read(&mut buffer[..read_limit]) {
            Ok(0) => return Ok(output),
            Ok(count) if count <= remaining => output.extend_from_slice(&buffer[..count]),
            Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}
