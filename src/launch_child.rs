//! The GUI retains the launcher's PID across exec, so it also owns the warm helpers.
pub const WARM_PID: &str = "FLEA_LAUNCH_WARM_PID";

#[cfg(unix)]
unsafe extern "C" {
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
}

/// Sample output: "4243,4244".
pub fn render(pids: &[i32]) -> String {
    let words: Vec<_> = pids.iter().map(i32::to_string).collect();
    words.join(",")
}

/// The positive pids in the launcher's words; anything else names no child.
pub fn parse(text: &str) -> Vec<i32> {
    text.split(',')
        .filter_map(|word| word.parse().ok())
        .filter(|pid| *pid > 0)
        .collect()
}

/// Waits for each child to end, so none stays a zombie.
pub fn reap(pids: &[i32]) {
    for pid in pids {
        wait_for(*pid);
    }
}

fn wait_for(pid: i32) {
    #[cfg(unix)]
    {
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
    #[cfg(not(unix))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_children_cross_the_exec_and_nothing_else_is_waited_for() {
        assert_eq!(parse(&render(&[4243, 4244])), [4243, 4244]);
        assert_eq!(parse("4243"), [4243]);
        assert_eq!(parse("0,-1,x,,4244"), [4244]);
        assert!(parse("").is_empty());
    }

    #[test]
    fn a_reaped_child_is_no_zombie() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        reap(&[child.id() as i32, 0]);
        // The status is gone, so a second wait finds no such child.
        assert!(child.wait().is_err());
    }
}
