// The worker's loop: one forked child per job, each reaped by its pidfd and answered once; see forkjail.rs.
use super::*;

/// A forked job child: its pid and pidfd, the caller's reply socket, when its wall clock runs out, and why it was stopped.
pub struct Running {
    pub pid: c_int,
    pub pidfd: OwnedFd,
    pub reply: OwnedFd,
    pub deadline: Instant,
    pub stop: Option<Stop>,
}

/// Why the worker killed a child: its caller cancelled or left, or its wall clock ran out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    Deadline,
}

impl Running {
    /// Kills the child; its verdict is sent once its pidfd says it has ended, so a verdict never precedes the reap.
    pub fn stop(&mut self, reason: Stop) {
        self.stop = Some(reason);
        let _ = crate::procsignal::signal_process(self.pid, SIGKILL);
    }
}

/// Reaps one ended child and answers its job; a child killed by a signal, the deadline's included, ran on the file and failed.
pub fn finish(job: Running) {
    let mut status: c_int = 0;
    let reaped = loop {
        // SAFETY: job.pid names our child and status points to writable storage.
        let result = unsafe { waitpid(job.pid, &mut status, 0) };
        if result == job.pid {
            break true;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            break false;
        }
    };
    let verdict = if !reaped {
        NOT_STARTED
    } else if job.stop == Some(Stop::Cancelled) {
        CANCELLED
    } else {
        match std::process::ExitStatus::from_raw(status).code() {
            Some(CHILD_OK) if job.stop.is_none() => SUCCEEDED,
            Some(CHILD_MACHINE) => NOT_STARTED,
            Some(CHILD_JOB_MACHINE) if job.stop.is_none() => JOB_MACHINE,
            Some(CHILD_NO_SPACE) if job.stop.is_none() => NO_SPACE,
            Some(CHILD_BAD_IMAGE) if job.stop.is_none() => BAD_IMAGE,
            Some(CHILD_NO_CODEC) if job.stop.is_none() => NO_CODEC,
            _ => FAILED,
        }
    };
    // A closed or full reply socket is dropped so the worker can finish other jobs.
    let _ = fdpass::send_final_byte(job.reply, verdict);
}

// Sample request: the caller's payload with descriptors [input, output, reply]; the plan judges the payload.
fn start<'a>(
    message: fdpass::Received,
    plan: &dyn Fn(&[u8]) -> Option<Plan<'a>>,
    abi: i64,
    running: &mut Vec<Running>,
) {
    let mut fds = message.fds.into_iter();
    let (Some(input), Some(output), Some(reply), None) =
        (fds.next(), fds.next(), fds.next(), fds.next())
    else {
        return;
    };
    let Some(Plan {
        limits,
        deadline,
        work,
    }) = plan(&message.payload)
    else {
        let _ = fdpass::send_final_byte(reply, NOT_STARTED);
        return;
    };
    // SAFETY: The forked child immediately enters the job path and exits there.
    let pid = unsafe { fork() };
    if pid == 0 {
        child(input.as_raw_fd(), output.as_raw_fd(), abi, limits, work);
    }
    if pid < 0 {
        let _ = fdpass::send_final_byte(reply, NOT_STARTED);
        return;
    }
    drop(input);
    drop(output);
    // SAFETY: pid names the job child and pidfd_open takes no pointers.
    let raw = unsafe { pidfd_open(pid, 0) };
    if raw < 0 {
        // corner: with no descriptor there is no deadline to enforce, so the child is ended now and judges nothing.
        let _ = crate::procsignal::signal_process(pid, SIGKILL);
        let mut status: c_int = 0;
        // SAFETY: pid names our child and status points to writable storage.
        unsafe { waitpid(pid, &mut status, 0) };
        let _ = fdpass::send_final_byte(reply, NOT_STARTED);
        return;
    }
    // SAFETY: A nonnegative result is a new descriptor owned by this process.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    running.push(Running {
        pid,
        pidfd,
        reply,
        deadline: Instant::now() + deadline,
        stop: None,
    });
}

// Milliseconds to the nearest deadline, rounded up, or idle/infinite wait with no child running.
fn poll_timeout(running: &[Running], idle_deadline: Option<Instant>) -> c_int {
    let target = running
        .iter()
        .filter(|r| r.stop.is_none())
        .map(|r| r.deadline)
        .min()
        .or(idle_deadline);
    match target {
        None => -1,
        Some(at) => at
            .saturating_duration_since(Instant::now())
            .as_millis()
            .saturating_add(1)
            .min(c_int::MAX as u128) as c_int,
    }
}

/// Serves jobs until the caller closes its end; `plan` turns a request's payload into a job, or None to refuse it.
pub fn serve<'a>(requests: &OwnedFd, abi: i64, plan: &dyn Fn(&[u8]) -> Option<Plan<'a>>) -> i32 {
    serve_loop(requests, abi, plan, &mut || false, None)
}

/// As `serve`, exiting cleanly with 0 once no child runs and no request arrives for `idle_limit`.
pub fn serve_until_idle<'a>(
    requests: &OwnedFd,
    abi: i64,
    idle_limit: Duration,
    plan: &dyn Fn(&[u8]) -> Option<Plan<'a>>,
) -> i32 {
    serve_loop(requests, abi, plan, &mut || false, Some(idle_limit))
}

/// As `serve`, running `idle` one step at a time while no request waits and no child runs; it answers whether a step remains.
pub fn serve_idle<'a>(
    requests: &OwnedFd,
    abi: i64,
    plan: &dyn Fn(&[u8]) -> Option<Plan<'a>>,
    idle: &mut dyn FnMut() -> bool,
) -> i32 {
    serve_loop(requests, abi, plan, idle, None)
}

// Returns true when the request socket already has a message or hangup waiting without blocking.
fn request_pending(requests: &OwnedFd) -> bool {
    let mut fd = PollFd {
        fd: requests.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: fd is a single valid PollFd entry for a zero-timeout poll(2) check.
        let ready = unsafe { poll(&mut fd, 1, 0) };
        if ready < 0 && std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
            continue;
        }
        return ready > 0 && fd.revents != 0;
    }
}

fn serve_loop<'a>(
    requests: &OwnedFd,
    abi: i64,
    plan: &dyn Fn(&[u8]) -> Option<Plan<'a>>,
    idle: &mut dyn FnMut() -> bool,
    idle_limit: Option<Duration>,
) -> i32 {
    let mut running: Vec<Running> = Vec::new();
    let mut steps_left = true;
    let mut idle_deadline: Option<Instant> = None;
    loop {
        let mut drain_only = false;
        if running.is_empty() {
            if let Some(limit) = idle_limit {
                let deadline = *idle_deadline.get_or_insert_with(|| Instant::now() + limit);
                if Instant::now() >= deadline {
                    if !request_pending(requests) {
                        return 0;
                    }
                    drain_only = true;
                }
            }
        } else {
            idle_deadline = None;
        }
        let mut fds: Vec<PollFd> = Vec::with_capacity(running.len() * 2 + 1);
        fds.push(PollFd {
            fd: requests.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        });
        // A pidfd reads as ready when its child ends; a reply reads as ready for a cancel or a caller that hung up.
        for job in &running {
            fds.push(PollFd {
                fd: job.pidfd.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            });
            fds.push(PollFd {
                fd: if job.stop.is_none() {
                    job.reply.as_raw_fd()
                } else {
                    -1
                },
                events: POLLIN,
                revents: 0,
            });
        }
        // With idle steps left and no child running the poll only looks, so a request waits for one step at most.
        let idle_now = steps_left && running.is_empty() && idle_limit.is_none();
        let timeout = if idle_now || drain_only {
            0
        } else {
            poll_timeout(&running, idle_deadline)
        };
        // SAFETY: fds points to fds.len() valid PollFd entries for the duration of poll(2).
        let ready = unsafe { poll(fds.as_mut_ptr(), fds.len(), timeout) };
        if ready < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(EINTR) {
                continue;
            }
            return 1;
        }
        // Children first, so a verdict is never held behind a request.
        let now = Instant::now();
        let mut still = Vec::with_capacity(running.len());
        for (mut job, polled) in running.into_iter().zip(fds[1..].as_chunks::<2>().0) {
            if polled[1].revents != 0 {
                // A caller that hung up wants no answer either, so its child is ended rather than left to run to the deadline.
                let cancel = match fdpass::recv(job.reply.as_raw_fd()) {
                    Ok(None) => true,
                    Ok(Some(message)) => message.payload == [CANCEL] && message.fds.is_empty(),
                    Err(_) => false,
                };
                if cancel {
                    job.stop(Stop::Cancelled);
                }
            }
            if polled[0].revents & POLLIN != 0 {
                finish(job);
            } else {
                if job.stop.is_none() && now >= job.deadline {
                    job.stop(Stop::Deadline);
                }
                still.push(job);
            }
        }
        running = still;
        if fds[0].revents != 0 {
            idle_deadline = None;
            match fdpass::recv(requests.as_raw_fd()) {
                Ok(Some(message)) => start(message, plan, abi, &mut running),
                // The caller closed its end, so there will be no more work; bwrap's own init ends any child still running.
                Ok(None) => return 0,
                Err(e) if e.raw_os_error() == Some(EINTR) => {}
                // A malformed packet is dropped with its descriptors; anything else is a socket that no longer works.
                Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {}
                Err(_) => return 1,
            }
        }
        if ready == 0 && idle_now {
            steps_left = idle();
        }
    }
}
