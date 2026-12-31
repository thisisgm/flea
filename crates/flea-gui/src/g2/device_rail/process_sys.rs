//! Linux process-group signalling and non-reaping child observation.
use std::io;

unsafe extern "C" {
    pub(super) fn kill(pid: i32, sig: i32) -> i32;
    fn waitid(kind: i32, id: u32, info: *mut std::ffi::c_void, options: i32) -> i32;
}

const SIGKILL: i32 = 9;

#[cfg(test)]
type SignalHook = Box<dyn Fn(u32)>;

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
pub(super) fn set_signal_hook(callback: impl Fn(u32) + 'static) -> SignalHookGuard {
    SIGNAL_HOOK.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(callback));
    });
    SignalHookGuard
}

/// Observe a Linux child without reaping it, keeping its process group id reserved.
pub(super) fn leader_exited(pid: u32) -> io::Result<bool> {
    const P_PID: i32 = 1;
    const WNOHANG: i32 = 1;
    const WEXITED: i32 = 4;
    const WNOWAIT: i32 = 0x01000000;
    // Linux siginfo_t is 128 bytes; u64 supplies its required alignment.
    let mut info = [0u64; 16];
    // SAFETY: pid is our unreaped child; info holds the entire siginfo_t the call writes.
    let rc = unsafe {
        waitid(
            P_PID,
            pid,
            info.as_mut_ptr().cast(),
            WEXITED | WNOHANG | WNOWAIT,
        )
    };
    if rc == 0 {
        // Linux clears si_signo when no exit is available, as in clip::own::owner_live.
        Ok(info[0] != 0)
    } else {
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            Ok(false)
        } else {
            Err(error)
        }
    }
}

/// SIGKILL to the child's group; a pid that is not a real leader above 1 is never signalled.
pub(super) fn kill_group(pid: u32) {
    #[cfg(test)]
    if SIGNAL_HOOK.with(|hook| {
        let hook = hook.borrow();
        if let Some(callback) = hook.as_ref() {
            callback(pid);
            true
        } else {
            false
        }
    }) {
        return;
    }
    let Ok(leader) = i32::try_from(pid) else {
        return;
    };
    if leader > 1 {
        // SAFETY: kill(2) takes plain integers, and a negative leader above 1 names only that group.
        unsafe { kill(-leader, SIGKILL) };
    }
}
