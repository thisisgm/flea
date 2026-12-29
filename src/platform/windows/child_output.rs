//! Windows child stdout/stderr capture with bounded output and kernel-event wait (0% polling CPU).
use std::io::{self, Read};
use std::os::windows::io::AsRawHandle;
use std::process::{Child, ExitStatus, Output};
use std::time::Instant;
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::WaitForSingleObject;

fn read_bounded(
    pipe: Option<impl Read + Send + 'static>,
    limit: usize,
) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut r) = pipe {
            let mut buf = [0u8; 8192];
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
    if let Some(status) = child.try_wait()? {
        return Ok(status);
    }
    let left = deadline.saturating_duration_since(Instant::now());
    let wait_ms = u32::try_from(left.as_millis()).unwrap_or(u32::MAX - 1);
    let waited = unsafe { WaitForSingleObject(child.as_raw_handle(), wait_ms) };
    if waited == WAIT_OBJECT_0 {
        return child.wait();
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::new(io::ErrorKind::TimedOut, "child timed out"))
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
