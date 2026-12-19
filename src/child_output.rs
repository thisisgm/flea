// Captures grouped child output and exit under one monotonic deadline.
use crate::forkjail::{PollFd, POLLIN, SIGKILL};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, OwnedFd};
use std::process::{Child, ExitStatus, Output};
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
    let Some(stdout) = child.stdout.take() else {
        kill_and_reap(&mut child);
        return Err(io::Error::other("helper stdout was not piped"));
    };
    let stdout = Some(File::from(OwnedFd::from(stdout)));
    let output = capture_pipes(child, deadline, [stdout], [max_bytes], buffer)?;
    let ([bytes], status) = output;
    Ok((bytes, status))
}

// The caller groups the child and pipes stderr. Stdout may be piped or redirected to null.
pub fn capture_output(
    mut child: Child,
    deadline: Instant,
    limits: [usize; 2],
) -> io::Result<Output> {
    let stdout = child
        .stdout
        .take()
        .map(|pipe| File::from(OwnedFd::from(pipe)));
    let stderr = child
        .stderr
        .take()
        .map(|pipe| File::from(OwnedFd::from(pipe)));
    let ([stdout, stderr], status) =
        capture_pipes(child, deadline, [stdout, stderr], limits, &mut [0; 8192])?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn capture_pipes<const N: usize>(
    mut child: Child,
    deadline: Instant,
    mut pipes: [Option<File>; N],
    limits: [usize; N],
    buffer: &mut [u8],
) -> io::Result<([Vec<u8>; N], ExitStatus)> {
    // Wait for EOF first so the group leader stays unreaped while a descendant holds a pipe.
    let result = read(&mut pipes, deadline, limits, buffer)
        .and_then(|bytes| wait(&mut child, deadline).map(|status| (bytes, status)));
    if result.is_err() {
        kill_and_reap(&mut child);
    }
    result
}

fn kill_and_reap(child: &mut Child) {
    let _ = crate::procsignal::signal_group(child.id() as i32, SIGKILL);
    let _ = child.kill();
    let _ = child.wait();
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

fn read<const N: usize>(
    pipes: &mut [Option<File>; N],
    deadline: Instant,
    limits: [usize; N],
    buffer: &mut [u8],
) -> io::Result<[Vec<u8>; N]> {
    let mut output: [Vec<u8>; N] = std::array::from_fn(|_| Vec::new());
    let mut fds = pipes.each_ref().map(|pipe| PollFd {
        fd: pipe.as_ref().map_or(-1, AsRawFd::as_raw_fd),
        events: POLLIN,
        revents: 0,
    });
    while fds.iter().any(|fd| fd.fd >= 0) {
        let left = time_left(deadline)?;
        let timeout_ms = left.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32;
        // SAFETY: fds contains N valid pollfd entries. This worker owns the pipe readers.
        let ready = unsafe { poll(fds.as_mut_ptr(), N, timeout_ms) };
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
        for (i, fd) in fds.iter_mut().enumerate() {
            if fd.revents == 0 {
                continue;
            }
            if fd.revents & (POLLIN | POLLHUP) == 0 {
                return Err(io::Error::other("helper output became unreadable"));
            }
            let Some(pipe) = &mut pipes[i] else { continue };
            let remaining = limits[i] - output[i].len();
            let read_limit = buffer.len().min(remaining.saturating_add(1));
            match pipe.read(&mut buffer[..read_limit]) {
                Ok(0) => {
                    pipes[i] = None;
                    fd.fd = -1;
                }
                Ok(count) if count <= remaining => output[i].extend_from_slice(&buffer[..count]),
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(output)
}
