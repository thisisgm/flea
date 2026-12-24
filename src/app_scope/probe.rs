use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) const PROBE_BUDGET: Duration = Duration::from_millis(50);

pub(super) fn manager_is_live(path: &Path, euid: u32, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    let Ok(stream) = crate::ipc::connect::once_nonblocking(path) else {
        return false;
    };

    let mut auth = String::from("\0AUTH EXTERNAL ");
    for digit in euid.to_string().chars() {
        // Each ASCII decimal digit is 0x30 through 0x39.
        auth.push('3');
        auth.push(digit);
    }
    auth.push_str("\r\n");
    let mut pending = auth.as_bytes();
    while !pending.is_empty() {
        match ready_io(&stream, libc::POLLOUT, deadline, |mut stream| {
            stream.write(pending)
        }) {
            Some(n) if n > 0 => pending = &pending[n..],
            _ => return false,
        }
    }

    let mut reply = [0; 128];
    let mut used = 0;
    while used < reply.len() {
        match ready_io(&stream, libc::POLLIN, deadline, |mut stream| {
            stream.read(&mut reply[used..])
        }) {
            Some(n) if n > 0 => used += n,
            _ => return false,
        }
        if reply[..used].windows(2).any(|pair| pair == b"\r\n") {
            return reply[..used].starts_with(b"OK ");
        }
    }
    false
}

fn ready_io(
    stream: &UnixStream,
    event: libc::c_short,
    deadline: Instant,
    mut operation: impl FnMut(&UnixStream) -> io::Result<usize>,
) -> Option<usize> {
    let mut fd = libc::pollfd {
        fd: stream.as_raw_fd(),
        events: event,
        revents: 0,
    };
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        // Round down so a retry never asks poll to wait beyond the shared deadline.
        // SAFETY: fd is one initialized pollfd and poll borrows it for this call only.
        let ready = unsafe { libc::poll(&mut fd, 1, left.as_millis() as libc::c_int) };
        if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if ready <= 0 || fd.revents & event == 0 || Instant::now() >= deadline {
            return None;
        }
        match operation(stream) {
            Ok(n) => return Some(n),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) => {}
            Err(_) => return None,
        }
    }
    None
}
