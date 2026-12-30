//! Wait for the CLI to release its lease before collecting its process group.
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);
const CANCEL_GRACE: Duration = Duration::from_secs(35);

const QUIT_GRACE: Duration = Duration::from_secs(2);
const _: () = assert!(QUIT_GRACE.as_secs() < crate::backend::run::DRAIN_LIMIT.as_secs());
static QUITTING: AtomicBool = AtomicBool::new(false);

pub(crate) fn shutdown() {
    QUITTING.store(true, Ordering::Relaxed);
}

pub(super) fn spawn(command: &mut Command) -> io::Result<Child> {
    // SAFETY: setsid is async-signal-safe and creates a private session in the child.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

pub(super) fn wait(mut child: Child, cancel: &AtomicBool) -> io::Result<(ExitStatus, bool)> {
    let pid = i32::try_from(child.id()).map_err(io::Error::other)?;
    let mut deadline = None;
    let result = loop {
        if deadline.is_none() && cancel.load(Ordering::Relaxed) {
            // SAFETY: the child has not been reaped, so this PID still belongs to it.
            unsafe { libc::kill(pid, libc::SIGTERM) };
            deadline = Some(Instant::now() + CANCEL_GRACE);
        }
        // Quit can arrive during an ordinary cancellation while the helper releases its lease.
        if let Some(at) = &mut deadline
            && QUITTING.load(Ordering::Relaxed)
        {
            *at = (*at).min(Instant::now() + QUIT_GRACE);
        }
        match exited(pid) {
            Ok(true) => break Ok(()),
            Ok(false) if deadline.is_some_and(|at| Instant::now() >= at) => break Ok(()),
            Ok(false) => std::thread::sleep(POLL),
            Err(error) => break Err(error),
        }
    };
    if result.is_ok() {
        // SAFETY: waitid left the child unreaped, so its process group cannot be reused.
        unsafe { libc::kill(-pid, libc::SIGKILL) };
        sweep_session(pid);
    }
    // Delivery and cancellation can both be confirmed when SIGTERM arrives during teardown.
    let status = child.wait();
    result
        .and(status)
        .map(|status| (status, deadline.is_some() || cancel.load(Ordering::Relaxed)))
}

// A descendant can change process groups without leaving the session.
fn sweep_session(leader: i32) {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };
        if pid <= 1 || pid == leader {
            continue;
        }
        // SAFETY: getsid only reads the session ID of the candidate process.
        if unsafe { libc::getsid(pid) } != leader {
            continue;
        }
        // SAFETY: pidfd_open returns a new owned descriptor, or an error.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            continue;
        }
        // SAFETY: the successful syscall transferred this descriptor to us.
        let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        // SAFETY: the pidfd pins the process. Recheck membership before signaling the pinned process.
        unsafe {
            if libc::getsid(pid) == leader {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd.as_raw_fd(),
                    libc::SIGKILL,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                );
            }
        }
    }
}

fn exited(pid: i32) -> io::Result<bool> {
    // SAFETY: waitid initializes the info buffer on success, including when no exit is pending.
    unsafe {
        let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
        if libc::waitid(
            libc::P_PID,
            pid as u32,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
        ) == 0
        {
            return Ok(info.assume_init().si_signo != 0);
        }
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::Interrupted {
        return Ok(false);
    }
    Err(error)
}
