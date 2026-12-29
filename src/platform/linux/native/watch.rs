//! Event-driven Linux directory watcher via `inotify_init1` + `eventfd` stop handle + `poll`.
//! Blocks indefinitely in `poll` at 0% idle CPU and zero periodic timer wakeups.
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::thread::JoinHandle;

const MASK: u32 = libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO
    | libc::IN_CLOSE_WRITE
    | libc::IN_ATTRIB
    | libc::IN_DELETE_SELF
    | libc::IN_MOVE_SELF;

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { libc::close(self.0) };
        }
    }
}

pub struct Watch {
    stop_fd: libc::c_int,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(dir: &Path, mut changed: impl FnMut() + Send + 'static) -> Option<Self> {
        let c_dir = CString::new(dir.as_os_str().as_bytes()).ok()?;
        let inotify = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if inotify < 0 {
            return None;
        }
        let inotify = Fd(inotify);
        let wd = unsafe { libc::inotify_add_watch(inotify.0, c_dir.as_ptr(), MASK) };
        if wd < 0 {
            return None;
        }
        let stop_fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if stop_fd < 0 {
            return None;
        }
        let thread = std::thread::Builder::new()
            .name("flea-watch".into())
            .spawn(move || {
                let _inotify = inotify;
                let mut fds = [
                    libc::pollfd {
                        fd: stop_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: _inotify.0,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                let mut buf = [0u8; 4096];
                loop {
                    let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, -1) };
                    if ready < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                        {
                            continue;
                        }
                        return;
                    }
                    if fds[0].revents != 0 {
                        return;
                    }
                    if fds[1].revents != 0 {
                        let mut saw = false;
                        while unsafe { libc::read(_inotify.0, buf.as_mut_ptr().cast(), buf.len()) }
                            > 0
                        {
                            saw = true;
                        }
                        if saw {
                            changed();
                        }
                    }
                }
            });
        match thread {
            Ok(thread) => Some(Self {
                stop_fd,
                thread: Some(thread),
            }),
            Err(_) => {
                unsafe { libc::close(stop_fd) };
                None
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let one = 1u64;
        unsafe { libc::write(self.stop_fd, (&raw const one).cast(), 8) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        unsafe { libc::close(self.stop_fd) };
    }
}
