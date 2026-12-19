use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

// poll(2) POLLIN, which for a pidfd is raised exactly once, when the child exits.
const POLLIN: i16 = 1;
// poll(2) fails with EINTR when a signal lands mid-wait, which is a retry and neither an exit nor a timeout.
const EINTR: i32 = 4;
// One descriptor is all this ever waits on, which is poll's nfds argument.
const ONE_FD: usize = 1;
// A whole millisecond is the finest timeout poll takes, and the remaining time is rounded up to one.
const NS_PER_MS: u128 = 1_000_000;

// poll(2) struct pollfd, whose three fields are int, short, short in that order.
#[repr(C)]
pub(crate) struct PollFd {
    pub(crate) fd: i32,
    pub(crate) events: i16,
    pub(crate) revents: i16,
}

// std already links the system libc, so the two symbols are declared here rather than taking a crate.
unsafe extern "C" {
    fn pidfd_open(pid: i32, flags: u32) -> i32;
    pub(crate) fn poll(fds: *mut PollFd, nfds: usize, timeout: i32) -> i32;
}

// A fork that failed under memory pressure says nothing about the file, so a child that never started is kept apart from one that ran and failed.
pub enum Ran {
    Succeeded,
    Failed,
    TimedOut,
    NotStarted,
}

// Test builds only: the blocking-wait count, so a test pins the wake to the exit event; a release build has none of it.
#[cfg(test)]
thread_local! {
    pub(crate) static POLL_WAITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn count_wait() {
    POLL_WAITS.with(|v| v.set(v.get() + 1));
}

#[cfg(not(test))]
fn count_wait() {}

// Test builds only: an errno the next exact wait answers as its failure, since no test can make pidfd_open or poll fail for a live child.
#[cfg(test)]
thread_local! {
    static FAIL_WAIT: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

// Sample input: test_fail_wait(Some(24)) makes the next wait answer Failed with EMFILE; None clears it.
#[cfg(test)]
pub(crate) fn test_fail_wait(errno: Option<i32>) {
    FAIL_WAIT.with(|f| f.set(errno));
}

// The deadline and both syscall failures have to end every process in the jail, not just bwrap.
fn kill_and_reap(jailed: &mut crate::backend::jail::Jailed) {
    crate::backend::jail::kill_tree(jailed);
}

// What one exact wait saw: the child's exit, the deadline, or a descriptor or poll failure that is the machine's.
pub(crate) enum Woke {
    Exited,
    Deadline,
    Failed(std::io::Error),
}

// Blocks on the child's exit event until the deadline, so the exit is seen when it happens and never at a poll step.
pub(crate) fn wait_for_exit(child: &std::process::Child, deadline: Instant) -> Woke {
    #[cfg(test)]
    if let Some(errno) = FAIL_WAIT.with(|f| f.take()) {
        return Woke::Failed(std::io::Error::from_raw_os_error(errno));
    }
    // A child that exited before this line is a zombie std has not waited on, so the pid is still ours and cannot have been reused.
    let raw = unsafe { pidfd_open(child.id() as i32, 0) };
    if raw < 0 {
        return Woke::Failed(std::io::Error::last_os_error());
    }
    // OwnedFd closes on Drop, so every path out of this function releases the descriptor without anyone remembering to.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        // Rounded up, not truncated, so a sub-millisecond remainder is waited out instead of truncating to a zero-timeout poll; left is recomputed against the fixed deadline every round, so nothing accumulates.
        let ms = left.as_nanos().div_ceil(NS_PER_MS).min(i32::MAX as u128) as i32;
        let mut fds = PollFd {
            fd: pidfd.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        count_wait();
        let ready = unsafe { poll(&mut fds, ONE_FD, ms) };
        if ready > 0 && fds.revents & POLLIN != 0 {
            return Woke::Exited;
        }
        if ready == 0 {
            return Woke::Deadline;
        }
        // A ready descriptor with no POLLIN cannot happen for a pidfd, and any poll error but EINTR is the machine's.
        let err = if ready > 0 {
            std::io::Error::other("pidfd ready without POLLIN")
        } else {
            std::io::Error::last_os_error()
        };
        if ready > 0 || err.raw_os_error() != Some(EINTR) {
            return Woke::Failed(err);
        }
    }
}

// thumbargv builds the inner argv and sandbox wraps it; this runs the result and reports which of the four Ran outcomes happened.
pub fn run_with_timeout(full: &[String], limit: Duration) -> Ran {
    run(full, limit, None)
}

// An internal worker reserves one exit code for a content refusal. Wrapper errors and signals are machine failures.
pub(crate) fn run_with_refusal_code(full: &[String], limit: Duration, refusal: i32) -> Ran {
    run(full, limit, Some(refusal))
}

fn run(full: &[String], limit: Duration, refusal: Option<i32>) -> Ran {
    let mut jailed = match crate::backend::jail::spawn_jailed(full, |cmd| {
        cmd.stdin(std::process::Stdio::null());
        cmd.stdout(std::process::Stdio::null());
        cmd.stderr(std::process::Stdio::null());
    }) {
        Ok(j) => j,
        Err(_) => return Ran::NotStarted,
    };
    match wait_for_exit(&jailed.child, Instant::now() + limit) {
        // poll says only that the child exited, so the status itself still comes from wait.
        Woke::Exited => verdict(&mut jailed.child, refusal),
        // A decoder still running at the deadline reports Timeout, so a slow share never records a permanent marker.
        Woke::Deadline => {
            kill_and_reap(&mut jailed);
            Ran::TimedOut
        }
        // corner: a descriptor this process could not open or a poll that failed is the machine's fault and never the file's, so no marker is recorded, see AGENTS.md "Thumbnail pool".
        Woke::Failed(_) => {
            kill_and_reap(&mut jailed);
            Ran::NotStarted
        }
    }
}

// Reading the status is its own function so a test can reap the child first and drive the wait that fails.
fn verdict(child: &mut std::process::Child, refusal: Option<i32>) -> Ran {
    match child.wait() {
        Ok(status) if status.success() => Ran::Succeeded,
        // A child that exited non-zero ran on the file, which is the decoder's own verdict on it.
        Ok(status) if refusal.is_none() || status.code() == refusal => Ran::Failed,
        Ok(_) => Ran::NotStarted,
        // corner: a wait this process could not complete is the machine's fault and never the file's, so no marker is recorded, see AGENTS.md "Thumbnail pool".
        Err(_) => Ran::NotStarted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The pool's shipped deadline, repeated here so a test that must not hit one says which one it means.
    const A_LONG_LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn a_hung_child_is_killed_at_the_deadline() {
        let full = vec!["/usr/bin/sleep".to_string(), "600".to_string()];
        let started = Instant::now();
        // thumbs.rs ships JOB_TIMEOUT at 20 s, so this pins the kill to whatever deadline it was given.
        assert!(matches!(
            run_with_timeout(&full, Duration::from_millis(300)),
            Ran::TimedOut
        ));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_deadline_kill_is_not_a_decoder_verdict() {
        let full = vec!["/usr/bin/sleep".to_string(), "600".to_string()];
        assert!(matches!(
            run_with_timeout(&full, Duration::from_millis(200)),
            Ran::TimedOut
        ));
        assert!(matches!(
            run_with_timeout(&["/usr/bin/false".to_string()], A_LONG_LIMIT),
            Ran::Failed
        ));
    }

    #[test]
    fn a_child_that_never_started_is_told_apart_from_one_that_ran_and_failed() {
        // A missing program never touched the file; /usr/bin/false ran and exited non-zero, which is what a marker is for.
        let one = |p: &str| run_with_timeout(&[p.to_string()], A_LONG_LIMIT);
        assert!(matches!(one("/definitely/not/here"), Ran::NotStarted));
        assert!(matches!(one("/usr/bin/false"), Ran::Failed));
        assert!(matches!(one("/usr/bin/true"), Ran::Succeeded));
    }

    // Declared here and not beside pidfd_open, because only this test reaps a child the production code owns.
    unsafe extern "C" {
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }

    #[test]
    fn a_failed_wait_is_told_apart_from_a_child_that_ran_and_failed() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        let pid = child.id() as i32;
        let mut status: i32 = 0;
        // Reaping the child here is what leaves the verdict's own wait nothing to reap, which is the ECHILD it cannot otherwise be shown.
        assert_eq!(unsafe { waitpid(pid, &mut status, 0) }, pid);
        assert!(matches!(verdict(&mut child, None), Ran::NotStarted));
    }

    #[test]
    fn a_child_is_noticed_when_it_exits_rather_than_at_the_next_poll_boundary() {
        // One blocking poll answers the exit event itself; a stepped waiter would block many times.
        let full = vec!["/usr/bin/sleep".to_string(), "0.050".to_string()];
        POLL_WAITS.with(|v| v.set(0));
        assert!(matches!(
            run_with_timeout(&full, A_LONG_LIMIT),
            Ran::Succeeded
        ));
        assert_eq!(
            POLL_WAITS.with(|v| v.get()),
            1,
            "the wait woke on the exit event, not a poll step"
        );
    }

    #[test]
    fn a_descriptor_still_opens_on_a_child_that_exited_before_the_wait_began() {
        let mut child = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        // Nothing here reaps it, so this is exactly the zombie state run_with_timeout can find its child in.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let stat = std::fs::read_to_string(format!("/proc/{}/stat", child.id())).unwrap();
            let state = stat.rsplit_once(") ").unwrap().1.chars().next().unwrap();
            if state == 'Z' {
                break;
            }
            assert!(Instant::now() < deadline, "the child did not become a zombie");
            std::thread::sleep(Duration::from_millis(1));
        }
        let raw = unsafe { pidfd_open(child.id() as i32, 0) };
        assert!(raw >= 0, "pidfd_open on an unreaped exited child failed");
        let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut fds = PollFd {
            fd: pidfd.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        assert_eq!(unsafe { poll(&mut fds, ONE_FD, 0) }, 1);
        assert!(fds.revents & POLLIN != 0);
        assert!(child.wait().unwrap().success());
    }

    // A no-op handler, because a signal with no handler is not delivered and so never interrupts poll.
    extern "C" fn on_alarm(_sig: i32) {}

    // Declared here and not beside pidfd_open, because only this test aims a signal at a thread.
    unsafe extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
        fn pthread_self() -> u64;
        fn pthread_kill(thread: u64, sig: i32) -> i32;
    }

    // Fires SIGALRM at the calling thread five times, so several land inside whatever wait that thread then enters.
    fn signal_this_thread_five_times() {
        // SIGALRM, whose default action is to terminate, so a no-op handler is the safe thing to install.
        const SIGALRM: i32 = 14;
        const SIGNALS: usize = 5;
        const APART: Duration = Duration::from_millis(20);
        let handler = on_alarm as extern "C" fn(i32);
        assert_ne!(unsafe { signal(SIGALRM, handler as usize) }, usize::MAX);
        // The signal has to land on the thread sitting in poll, so it is aimed at this thread and not at the process.
        let waiting = unsafe { pthread_self() };
        std::thread::spawn(move || {
            for _ in 0..SIGNALS {
                std::thread::sleep(APART);
                unsafe { pthread_kill(waiting, SIGALRM) };
            }
        });
    }

    #[test]
    fn a_signal_during_the_wait_is_a_retry_and_not_a_kill() {
        // Long enough that four of the five signals land while the child is still running.
        const CHILD_SLEEP: Duration = Duration::from_millis(200);
        signal_this_thread_five_times();
        let full = vec![
            "/usr/bin/sleep".to_string(),
            format!("{:.3}", CHILD_SLEEP.as_secs_f64()),
        ];
        let started = Instant::now();
        let ran = run_with_timeout(&full, A_LONG_LIMIT);
        let took = started.elapsed();
        assert!(
            matches!(ran, Ran::Succeeded),
            "the child was killed rather than waited for again"
        );
        assert!(took >= CHILD_SLEEP, "the child was cut short at {:?}", took);
    }

    #[test]
    fn a_signal_does_not_hand_the_deadline_over_to_a_blocking_wait() {
        // A deadline far shorter than the child, so a retry that dropped the deadline would run the whole 5 s.
        const LIMIT: Duration = Duration::from_millis(150);
        const CHILD_SLEEP: Duration = Duration::from_secs(5);
        // Between the deadline and the child, so neither a slow box nor a fast one can decide the verdict.
        const STILL_DEADLINED: Duration = Duration::from_millis(3000);
        signal_this_thread_five_times();
        let full = vec![
            "/usr/bin/sleep".to_string(),
            format!("{:.3}", CHILD_SLEEP.as_secs_f64()),
        ];
        let started = Instant::now();
        let ran = run_with_timeout(&full, LIMIT);
        let took = started.elapsed();
        assert!(
            matches!(ran, Ran::TimedOut),
            "the deadline was lost to the EINTR retries"
        );
        assert!(took >= LIMIT, "the deadline fired early at {:?}", took);
        assert!(
            took < STILL_DEADLINED,
            "the deadline was lost to the EINTR retries, at {:?}",
            took
        );
    }
}
