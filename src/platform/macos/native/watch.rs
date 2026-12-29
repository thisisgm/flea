//! Event-driven macOS directory watcher via `kqueue` (`EVFILT_VNODE`) + self-pipe stop fd.
//! Blocks indefinitely in `kevent` at 0% idle CPU and zero periodic timer wakeups.
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::thread::JoinHandle;

const VNODE_EVENTS: u32 = libc::NOTE_WRITE
    | libc::NOTE_EXTEND
    | libc::NOTE_ATTRIB
    | libc::NOTE_LINK
    | libc::NOTE_RENAME
    | libc::NOTE_DELETE;

pub struct Watch {
    stop_write: libc::c_int,
    thread: Option<JoinHandle<()>>,
}

struct Fd(libc::c_int);

impl Drop for Fd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe { libc::close(self.0) };
        }
    }
}

impl Watch {
    pub fn start(dir: &Path, mut changed: impl FnMut() + Send + 'static) -> Option<Self> {
        let c_dir = CString::new(dir.as_os_str().as_bytes()).ok()?;
        let dir_fd = unsafe { libc::open(c_dir.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
        if dir_fd < 0 {
            return None;
        }
        let dir_fd = Fd(dir_fd);
        let kq = unsafe { libc::kqueue() };
        if kq < 0 {
            return None;
        }
        let kq = Fd(kq);
        let mut pipe = [-1 as libc::c_int; 2];
        if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
            return None;
        }
        let stop_read = Fd(pipe[0]);
        let stop_write = pipe[1];
        for fd in [stop_read.0, stop_write] {
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
        }

        let regs = [
            libc::kevent {
                ident: dir_fd.0 as libc::uintptr_t,
                filter: libc::EVFILT_VNODE,
                flags: libc::EV_ADD | libc::EV_CLEAR,
                fflags: VNODE_EVENTS,
                data: 0,
                udata: std::ptr::null_mut(),
            },
            libc::kevent {
                ident: stop_read.0 as libc::uintptr_t,
                filter: libc::EVFILT_READ,
                flags: libc::EV_ADD | libc::EV_CLEAR,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            },
        ];
        let registered = unsafe {
            libc::kevent(
                kq.0,
                regs.as_ptr(),
                regs.len() as libc::c_int,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
            )
        };
        if registered < 0 {
            unsafe { libc::close(stop_write) };
            return None;
        }

        let thread = std::thread::Builder::new()
            .name("flea-watch".into())
            .spawn(move || {
                let _dir = dir_fd;
                let _kq = kq;
                let _stop = stop_read;
                let mut events: [libc::kevent; 4] = unsafe { std::mem::zeroed() };
                loop {
                    let n = unsafe {
                        libc::kevent(
                            _kq.0,
                            std::ptr::null(),
                            0,
                            events.as_mut_ptr(),
                            events.len() as libc::c_int,
                            std::ptr::null(),
                        )
                    };
                    if n < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
                        {
                            continue;
                        }
                        return;
                    }
                    let mut saw_change = false;
                    for event in &events[..n as usize] {
                        if event.ident == _stop.0 as libc::uintptr_t {
                            return;
                        }
                        if event.ident == _dir.0 as libc::uintptr_t {
                            saw_change = true;
                        }
                    }
                    if saw_change {
                        changed();
                    }
                }
            });
        match thread {
            Ok(thread) => Some(Self {
                stop_write,
                thread: Some(thread),
            }),
            Err(_) => {
                unsafe { libc::close(stop_write) };
                None
            }
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let byte = 1u8;
        unsafe {
            libc::write(self.stop_write, (&raw const byte).cast(), 1);
            libc::close(self.stop_write);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
