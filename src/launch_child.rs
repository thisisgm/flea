//! The GUI retains the launcher's PID across exec, so it also owns the warm helper.
pub const WARM_PID: &str = "FLEA_LAUNCH_WARM_PID";

unsafe extern "C" {
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
}

pub fn reap(pid: i32) {
    if pid <= 0 {
        return;
    }
    loop {
        // SAFETY: A positive PID can wait only for this process's child. A null status is allowed.
        if unsafe { waitpid(pid, std::ptr::null_mut(), 0) } >= 0
            || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
        {
            return;
        }
    }
}
