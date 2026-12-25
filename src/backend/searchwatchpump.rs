// Leading-edge wake after quiet, then gathered bursts with a trailing flush; eventfd interrupts idle and cooldown waits.
use super::searchwatch::Core;
use std::ffi::c_int;
use std::sync::Arc;
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_millis(150);
const CAP: Duration = Duration::from_secs(1);
const GAP: Duration = Duration::from_secs(1);
// Drain the kernel inotify queue periodically inside the gap so sustained writes neither spin nor overflow.
const DRAIN_STEP: Duration = Duration::from_millis(100);

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: usize, timeout: c_int) -> c_int;
}

enum Wait {
    Ready,
    Timeout,
    Stop,
    Failed,
}

fn poll_fds(fds: &mut [PollFd], timeout_ms: c_int) -> c_int {
    loop {
        let result = unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout_ms) };
        if result < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        }
        return result;
    }
}

fn wait_watch(fd: c_int, stop: c_int, timeout_ms: c_int) -> Wait {
    let mut fds = [
        PollFd { fd, events: 1, revents: 0 },
        PollFd { fd: stop, events: 1, revents: 0 },
    ];
    let result = poll_fds(&mut fds, timeout_ms);
    if fds[1].revents != 0 {
        return Wait::Stop;
    }
    if result < 0 || fds[0].revents & !1 != 0 {
        return Wait::Failed;
    }
    if result == 0 { Wait::Timeout } else { Wait::Ready }
}

fn wait_stop(stop: c_int, timeout: Duration) -> bool {
    let ms = timeout.as_millis().clamp(1, CAP.as_millis()) as c_int;
    let mut fds = [PollFd { fd: stop, events: 1, revents: 0 }];
    let result = poll_fds(&mut fds, ms);
    result < 0 || fds[0].revents != 0
}

fn due(first: Instant, latest: Instant, last: Instant) -> Instant {
    (latest + QUIET).min(first + CAP).max(last + GAP)
}

pub(crate) fn pump(core: Arc<Core>, fd: c_int, stop: c_int) {
    let mut last_signal: Option<Instant> = None;
    let mut last_structural: Option<Instant> = None;
    loop {
        match wait_watch(fd, stop, -1) {
            Wait::Stop => return,
            Wait::Failed => {
                core.failed();
                return;
            }
            Wait::Timeout => continue,
            Wait::Ready => {}
        }
        let burst = core.read_burst();
        if !burst.any {
            continue;
        }
        let now = Instant::now();
        let signal_ready = last_signal.is_none_or(|at| now.saturating_duration_since(at) >= GAP);
        let structural_ready = burst.structural
            && last_structural.is_none_or(|at| now.saturating_duration_since(at) >= GAP);
        if burst.urgent || signal_ready || structural_ready {
            if core.signal_pending() {
                last_signal = Some(now);
                if burst.structural {
                    last_structural = Some(now);
                }
            }
            continue;
        }
        let first = now;
        let mut latest = now;
        let mut saw_structural = burst.structural;
        let Some(last) = last_signal else {
            continue;
        };
        loop {
            let now = Instant::now();
            let target = due(first, latest, last);
            if now >= target {
                break;
            }
            let left = target.saturating_duration_since(now);
            if now < last + GAP {
                if wait_stop(stop, left.min(DRAIN_STEP)) {
                    return;
                }
                let more = core.read_burst();
                if more.any {
                    latest = Instant::now();
                    saw_structural |= more.structural;
                    let struct_now = more.structural
                        && last_structural
                            .is_none_or(|at| latest.saturating_duration_since(at) >= GAP);
                    if more.urgent || struct_now {
                        break;
                    }
                }
            } else {
                let ms = left.as_millis().clamp(1, CAP.as_millis()) as c_int;
                match wait_watch(fd, stop, ms) {
                    Wait::Stop => return,
                    Wait::Failed => {
                        core.failed();
                        return;
                    }
                    Wait::Timeout => break,
                    Wait::Ready => {
                        let more = core.read_burst();
                        if more.any {
                            latest = Instant::now();
                            saw_structural |= more.structural;
                            if more.urgent {
                                break;
                            }
                        }
                    }
                }
            }
        }
        let tail = core.read_burst();
        saw_structural |= tail.structural;
        if core.signal_pending() {
            let now = Instant::now();
            last_signal = Some(now);
            if saw_structural {
                last_structural = Some(now);
            }
        }
    }
}
