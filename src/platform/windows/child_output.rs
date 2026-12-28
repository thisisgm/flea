//! Windows child stdout/stderr capture with bounded output and monotonic deadline.
use std::io::{self, Read};
use std::process::{Child, ExitStatus, Output};
use std::time::{Duration, Instant};

fn read_bounded(pipe: Option<impl Read + Send + 'static>, limit: usize) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut r) = pipe {
            let mut buf = [0u8; 4096];
            while out.len() < limit {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let take = n.min(limit - out.len());
                        out.extend_from_slice(&buf[..take]);
                    }
                }
            }
        }
        out
    })
}

fn wait_until(child: &mut Child, deadline: Instant) -> io::Result<ExitStatus> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(io::ErrorKind::TimedOut, "child timed out"));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn capture(
    mut child: Child,
    deadline: Instant,
    max_bytes: usize,
    _buffer: &mut [u8],
) -> io::Result<(Vec<u8>, ExitStatus)> {
    let stdout = child.stdout.take();
    let handle = read_bounded(stdout, max_bytes);
    let status = wait_until(&mut child, deadline)?;
    let bytes = handle.join().unwrap_or_default();
    Ok((bytes, status))
}

pub fn capture_output(
    mut child: Child,
    deadline: Instant,
    limits: [usize; 2],
) -> io::Result<Output> {
    let h_out = read_bounded(child.stdout.take(), limits[0]);
    let h_err = read_bounded(child.stderr.take(), limits[1]);
    let status = wait_until(&mut child, deadline)?;
    let stdout = h_out.join().unwrap_or_default();
    let stderr = h_err.join().unwrap_or_default();
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}
