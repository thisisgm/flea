use std::{
    io::{self, Read},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::{
        atomic::{AtomicI32, Ordering},
        OnceLock,
    },
};

static SIGNAL_FD: AtomicI32 = AtomicI32::new(-1);
static SOCKETS: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

unsafe extern "C" {
    fn __errno_location() -> *mut i32;
    fn send(fd: i32, buffer: *const u8, length: usize, flags: i32) -> isize;
}

pub(super) fn enable() -> io::Result<()> {
    if SOCKETS.get().is_none() {
        let (read, write) = UnixStream::pair()?;
        read.set_nonblocking(true)?;
        write.set_nonblocking(true)?;
        let _ = SOCKETS.set((read, write));
    }
    let (_, write) = SOCKETS.get().expect("wake sockets initialized");
    SIGNAL_FD.store(write.as_raw_fd(), Ordering::Relaxed);
    Ok(())
}

pub(super) fn ring() {
    const MSG_NOSIGNAL: i32 = 0x4000;
    let fd = SIGNAL_FD.load(Ordering::Relaxed);
    if fd >= 0 {
        // SAFETY: Linux errno is thread-local, send is signal-safe, and the nonblocking fd lives for the process.
        unsafe {
            let errno = __errno_location();
            let saved = *errno;
            send(fd, [1].as_ptr(), 1, MSG_NOSIGNAL);
            *errno = saved;
        }
    }
}

pub(super) fn fd() -> i32 {
    SOCKETS.get().map_or(-1, |(read, _)| read.as_raw_fd())
}

pub(super) fn drain() {
    if let Some((read, _)) = SOCKETS.get() {
        let mut read = read;
        let mut buffer = [0; 256];
        loop {
            match read.read(&mut buffer) {
                Ok(count) if count > 0 => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    }
}
