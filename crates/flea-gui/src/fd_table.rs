//! Grows the kernel's file descriptor table while the process still has one thread.
#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

// fcntl(2) F_DUPFD_CLOEXEC on every Linux target: F_LINUX_SPECIFIC_BASE (1024) plus 6.
#[cfg(unix)]
const F_DUPFD_CLOEXEC: i32 = 1030;
// The table starts at 64 slots; the kernel sizes the grown one to hold this descriptor.
#[cfg(unix)]
const LAST_FD: i32 = 255;

#[cfg(unix)]
unsafe extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

/// A table grown by a process with threads waits out synchronize_rcu(), about 10 ms, and the swapchain used to pay it.
/// Returns the slot it reached, or None when the descriptor limit is lower and the table grows on demand as before.
pub(crate) fn pregrow() -> Option<i32> {
    #[cfg(not(unix))]
    {
        return None;
    }
    #[cfg(unix)]
    {
        let held = File::open("/dev/null").ok()?;
        // SAFETY: `held` is open for the whole call, and F_DUPFD_CLOEXEC takes one int argument.
        let reached = unsafe { fcntl(held.as_raw_fd(), F_DUPFD_CLOEXEC, LAST_FD) };
        if reached < 0 {
            return None;
        }
        // SAFETY: fcntl just returned this descriptor and nothing else owns it, so dropping it closes it once.
        drop(unsafe { OwnedFd::from_raw_fd(reached) });
        Some(reached)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // fcntl(2) F_GETFD, which fails on a descriptor that is not open.
    const F_GETFD: i32 = 1;
    const PROBE: &str = "FLEA_FD_TABLE_PROBE";

    fn table_slots() -> u32 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = status.lines().find_map(|line| line.strip_prefix("FDSize:"));
        line.unwrap().trim().parse().unwrap()
    }

    // Other tests open files in this process, so the counts are read in a child that runs only this one.
    #[test]
    fn pregrow_grows_the_table_and_leaves_no_descriptor_open() {
        if std::env::var_os(PROBE).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--test-threads=1"])
                .arg("fd_table::tests::pregrow_grows_the_table_and_leaves_no_descriptor_open")
                .env(PROBE, "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let open = || std::fs::read_dir("/proc/self/fd").unwrap().count();
        let before = open();
        let reached = pregrow().expect("the descriptor limit allows 255");
        assert!(reached >= LAST_FD);
        // SAFETY: F_GETFD only reads the flags of a descriptor number, open or not.
        assert_eq!(unsafe { fcntl(reached, F_GETFD) }, -1, "still open");
        assert_eq!(open(), before, "a descriptor leaked");
        assert!(table_slots() > LAST_FD as u32);
    }
}
