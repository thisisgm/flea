//! Linux pidfd, poll, waitid, and signal wrappers for AirDrop process tracking.
use std::time::{Duration, Instant};

pub(super) const SIGKILL: i32 = 9;
pub(crate) const SIGTERM: i32 = 15;
pub(super) const SIGHUP: i32 = 1;
pub(super) const SIGINT: i32 = 2;
pub(super) const SIG_DFL: usize = 0;
// pidfd_open and pidfd_send_signal carry these numbers on every architecture Flea ships for.
pub(super) const SYS_PIDFD_SEND_SIGNAL: i64 = 424;
pub(super) const SYS_PIDFD_OPEN: i64 = 434;
pub(super) const POLLIN: i16 = 1;
const SLICE_MS: i32 = 50;
// Three runs a window, so more than twenty windows fit; one past that is refused, never run untracked.
pub(super) const SLOTS: usize = 64;

#[repr(C)]
pub(super) struct PollFd {
    pub(super) fd: i32,
    pub(super) events: i16,
    pub(super) revents: i16,
}

unsafe extern "C" {
    pub(super) fn syscall(number: i64, ...) -> i64;
    pub(super) fn poll(fds: *mut PollFd, count: usize, timeout: i32) -> i32;
    pub(super) fn close(fd: i32) -> i32;
    pub(super) fn signal(signum: i32, handler: usize) -> usize;
    pub(super) fn raise(signum: i32) -> i32;
    pub(super) fn kill(pid: i32, signum: i32) -> i32;
    pub(super) fn getpid() -> i32;
    pub(super) fn gettid() -> i32;
    pub(super) fn tgkill(pid: i32, tid: i32, signum: i32) -> i32;
    pub(super) fn waitid(kind: i32, id: u32, info: *mut std::ffi::c_void, options: i32) -> i32;
}

#[cfg(test)]
type SignalHook = Box<dyn Fn(Option<i32>, Option<u32>, i32)>;

#[cfg(test)]
thread_local! {
    static SIGNAL_HOOK: std::cell::RefCell<Option<SignalHook>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(super) struct SignalHookGuard;

#[cfg(test)]
impl Drop for SignalHookGuard {
    fn drop(&mut self) {
        SIGNAL_HOOK.with(|hook| {
            *hook.borrow_mut() = None;
        });
    }
}

#[cfg(test)]
pub(super) fn set_signal_hook(
    callback: impl Fn(Option<i32>, Option<u32>, i32) + 'static,
) -> SignalHookGuard {
    SIGNAL_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(callback));
    });
    SignalHookGuard
}

// SIGTERM lets `flea-airdrop radio up` give Wi-Fi back; a pidfd never names a reused pid, and a process already gone answers ESRCH.
pub(super) fn terminate(pidfd: i32) {
    send(pidfd, SIGTERM);
}

pub(super) fn send(pidfd: i32, signum: i32) {
    #[cfg(test)]
    if SIGNAL_HOOK.with(|hook| {
        if let Some(callback) = hook.borrow().as_ref() {
            callback(Some(pidfd), None, signum);
            return true;
        }
        false
    }) {
        return;
    }
    // SAFETY: pidfd_send_signal takes the descriptor, the signal, a null info and no flags.
    unsafe {
        syscall(
            SYS_PIDFD_SEND_SIGNAL,
            i64::from(pidfd),
            i64::from(signum),
            0i64,
            0i64,
        )
    };
}

pub(super) fn terminate_pid(pid: u32) {
    send_pid(pid, SIGTERM);
}

pub(super) fn send_pid(pid: u32, signum: i32) {
    #[cfg(test)]
    if SIGNAL_HOOK.with(|hook| {
        if let Some(callback) = hook.borrow().as_ref() {
            callback(None, Some(pid), signum);
            return true;
        }
        false
    }) {
        return;
    }
    let Ok(pid) = i32::try_from(pid) else {
        return;
    };
    if pid > 1 {
        // SAFETY: kill takes a pid above 1 and a signal; the pid is this run's own child, not yet reaped.
        unsafe { kill(pid, signum) };
    }
}

// Polls the pidfds until each has exited or the time is up; syscalls only, so the signal handler can wait too.
pub(super) fn wait_all(fds: &[i32; SLOTS], within: Duration) {
    let deadline = Instant::now() + within;
    let mut set = [const {
        PollFd {
            fd: -1,
            events: POLLIN,
            revents: 0,
        }
    }; SLOTS];
    for (entry, fd) in set.iter_mut().zip(fds) {
        entry.fd = *fd;
    }
    loop {
        // An exited run stays readable until reaped, and a closed descriptor answers POLLNVAL: either is done.
        if set.iter().all(|entry| entry.fd < 0) {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let slice = (left.as_millis() as i32).clamp(1, SLICE_MS);
        // SAFETY: set is SLOTS live entries; poll skips negative descriptors.
        unsafe { poll(set.as_mut_ptr(), SLOTS, slice) };
        for entry in &mut set {
            if entry.revents != 0 {
                entry.fd = -1;
                entry.revents = 0;
            }
        }
    }
}
