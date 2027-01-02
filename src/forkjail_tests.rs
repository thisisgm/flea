use super::*;
use std::fs::File;
use std::io::Read;

unsafe extern "C" {
    fn getpid() -> c_int;
    fn pause() -> c_int;
    fn pipe(fds: *mut [c_int; 2]) -> c_int;
    fn write(fd: c_int, buf: *const std::ffi::c_void, count: usize) -> isize;
}

const THIS_TEST: &str =
    "forkjail::tests::a_caller_that_hangs_up_ends_its_child_before_the_deadline";
// Far past CHILD_WAIT_MS, so only the hang-up branch can end the child in time.
const DEADLINE: Duration = Duration::from_secs(600);
const CHILD_WAIT_MS: c_int = 5000;
// No address-space cap: the forked test process already maps more than a job would.
const LIMITS: Limits = Limits {
    cpu_seconds: 60,
    address_space: u64::MAX,
    file_size: u64::MAX,
};

// The job tells the test its pid on OUTPUT_FD, then waits forever.
fn report_pid_then_wait() -> i32 {
    // SAFETY: getpid takes no arguments and returns this child's pid.
    let pid = unsafe { getpid() }.to_le_bytes();
    // SAFETY: pid is a live buffer and OUTPUT_FD is the inherited pipe writer.
    unsafe { write(OUTPUT_FD, pid.as_ptr().cast(), pid.len()) };
    loop {
        // SAFETY: pause takes no arguments and waits for a signal in the job child.
        unsafe { pause() };
    }
}

#[test]
fn a_caller_that_hangs_up_ends_its_child_before_the_deadline() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP {THIS_TEST}: this kernel has no Landlock that can deny a truncation");
        return;
    };
    let (requests, worker_end) = fdpass::pair().unwrap();
    let serving = std::thread::spawn(move || {
        serve(&worker_end, abi, &|_| {
            Some(Plan {
                limits: LIMITS,
                deadline: DEADLINE,
                work: Box::new(report_pid_then_wait),
            })
        })
    });
    let mut ends = [0; 2];
    assert_eq!(
        // SAFETY: ends points to two writable descriptors.
        unsafe { pipe(&mut ends) },
        0,
        "the test could not make a pipe"
    );
    let (pid_reader, pid_writer) =
        // SAFETY: The successful pipe call returned two owned descriptors.
        unsafe { (File::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
    let input = File::open("/dev/null").unwrap();
    let (caller_reply, worker_reply) = fdpass::pair().unwrap();
    let job = [
        input.as_raw_fd(),
        pid_writer.as_raw_fd(),
        worker_reply.as_raw_fd(),
    ];
    fdpass::send(requests.as_raw_fd(), &[0], &job).unwrap();
    drop((input, pid_writer, worker_reply));
    let mut pid = [0u8; 4];
    (&pid_reader)
        .read_exact(&mut pid)
        .expect("the job never reported its pid");
    // SAFETY: pidfd_open takes the reported child pid and no pointers.
    let raw = unsafe { pidfd_open(i32::from_le_bytes(pid), 0) };
    assert!(raw >= 0, "the test could not open the job's pidfd");
    // SAFETY: raw is the new descriptor returned by the successful pidfd_open call.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut ended = PollFd {
        fd: pidfd.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    assert_eq!(
        // SAFETY: ended is one writable PollFd entry.
        unsafe { poll(&mut ended, 1, 0) },
        0,
        "the job ended before its caller hung up"
    );
    drop(caller_reply);
    assert_eq!(
        // SAFETY: ended is one writable PollFd entry.
        unsafe { poll(&mut ended, 1, CHILD_WAIT_MS) },
        1,
        "a hung-up caller's child ran on toward its deadline"
    );
    drop(requests);
    assert_eq!(
        serving.join().unwrap(),
        0,
        "serve did not end when the caller closed its requests"
    );
}

#[test]
fn idle_steps_run_between_requests_and_stop_when_none_remain() {
    let (requests, worker_end) = fdpass::pair().unwrap();
    let (told, heard) = std::sync::mpsc::channel();
    let (go, gone) = std::sync::mpsc::channel::<()>();
    let planned = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = planned.clone();
    let serving = std::thread::spawn(move || {
        let mut steps = 0;
        let plan = |_: &[u8]| -> Option<Plan<'static>> {
            seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            None
        };
        let code = serve_idle(&worker_end, 0, &plan, &mut || {
            steps += 1;
            let _ = told.send((steps, seen.load(std::sync::atomic::Ordering::SeqCst)));
            gone.recv_timeout(Duration::from_secs(5)).is_ok() && steps < 3
        });
        (code, steps)
    });
    let step = || heard.recv_timeout(Duration::from_secs(5));
    assert_eq!(step(), Ok((1, 0)));
    // During step 1: a packet without descriptors, then a real job; step 2 must see the job planned.
    let (reply, theirs) = fdpass::pair().unwrap();
    let fds = [theirs.as_raw_fd(), theirs.as_raw_fd(), theirs.as_raw_fd()];
    fdpass::send_byte(&reply, CANCEL).unwrap();
    fdpass::send(requests.as_raw_fd(), &[0], &[]).unwrap();
    fdpass::send(requests.as_raw_fd(), &[1], &fds).unwrap();
    drop(theirs);
    go.send(()).unwrap();
    assert_eq!(step(), Ok((2, 1)), "the job waited behind the idle steps");
    let refused = fdpass::recv(reply.as_raw_fd()).unwrap().unwrap();
    assert_eq!(
        refused.payload,
        [NOT_STARTED],
        "a job its plan refused did not start"
    );
    go.send(()).unwrap();
    assert_eq!(step(), Ok((3, 1)));
    go.send(()).unwrap();
    drop(requests);
    assert_eq!(serving.join().unwrap(), (0, 3));
    assert!(heard.try_recv().is_err(), "an idle step ran after the last");
}

#[test]
fn finish_reports_no_space_even_with_a_cancel_queued() {
    let (reply, worker_reply) = fdpass::pair().unwrap();
    // SAFETY: The child immediately calls _exit without touching inherited state.
    let pid = unsafe { fork() };
    assert!(pid >= 0);
    if pid == 0 {
        // SAFETY: This is the forked child, which exits without running inherited destructors.
        unsafe { _exit(CHILD_NO_SPACE) }
    }
    // SAFETY: pid names the unreaped test child and pidfd_open takes no pointers.
    let raw = unsafe { pidfd_open(pid, 0) };
    assert!(raw >= 0);
    // SAFETY: A successful pidfd_open returned a descriptor owned by the parent.
    let pidfd = unsafe { OwnedFd::from_raw_fd(raw) };
    fdpass::send_byte(&reply, CANCEL).unwrap();
    jobs::finish(jobs::Running {
        pid,
        pidfd,
        reply: worker_reply,
        deadline: Instant::now(),
        stop: None,
    });
    assert_eq!(
        fdpass::recv(reply.as_raw_fd()).unwrap().unwrap().payload,
        [NO_SPACE]
    );
}

#[test]
fn a_full_reply_queue_does_not_block_the_next_job() {
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP a_full_reply_queue_does_not_block_the_next_job: no usable Landlock ABI");
        return;
    };
    let (requests, worker_end) = fdpass::pair().unwrap();
    let (unread, shared) = fdpass::pair().unwrap();
    let (reply, dedicated) = fdpass::pair().unwrap();
    let packet = [42u8];
    let mut queued = 0;
    loop {
        // SAFETY: shared is an open packet socket and packet holds one readable byte.
        let sent = unsafe {
            libc::send(
                shared.as_raw_fd(),
                packet.as_ptr().cast(),
                packet.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        };
        if sent == -1 {
            assert_eq!(
                std::io::Error::last_os_error().raw_os_error(),
                Some(libc::EAGAIN)
            );
            break;
        }
        assert_eq!(sent, 1);
        queued += 1;
    }
    assert!(queued > 0);

    let serving = std::thread::spawn(move || {
        serve(&worker_end, abi, &|_| {
            Some(Plan {
                limits: LIMITS,
                deadline: DEADLINE,
                work: Box::new(|| CHILD_OK),
            })
        })
    });
    let input = File::open("/dev/null").unwrap();
    let submit = |output: &OwnedFd, reply: &OwnedFd| {
        let job = [input.as_raw_fd(), output.as_raw_fd(), reply.as_raw_fd()];
        fdpass::send(requests.as_raw_fd(), &[0], &job).unwrap();
    };
    let ready = |socket: &OwnedFd, events| {
        let mut polled = PollFd {
            fd: socket.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: polled is one writable PollFd entry.
        let count = unsafe { poll(&mut polled, 1, CHILD_WAIT_MS) };
        count == 1 && polled.revents & events != 0
    };
    submit(&shared, &shared);
    // The worker shuts down its receive side as it starts finalizing the first reply.
    assert!(ready(&shared, libc::POLLRDHUP));
    drop(shared);
    submit(&dedicated, &dedicated);
    drop(dedicated);

    let verdict =
        ready(&reply, POLLIN).then(|| fdpass::recv(reply.as_raw_fd()).unwrap().unwrap().payload);
    // Drain only after observing the second reply (or timing out), so a blocking worker can exit.
    for _ in 0..queued {
        assert_eq!(
            fdpass::recv(unread.as_raw_fd()).unwrap().unwrap().payload,
            packet
        );
    }
    if verdict.is_none() {
        assert!(
            ready(&reply, POLLIN),
            "the second job never finished after draining"
        );
    }
    drop(requests);
    assert_eq!(serving.join().unwrap(), 0);
    assert_eq!(
        verdict.as_deref(),
        Some([SUCCEEDED].as_slice()),
        "the second verdict must arrive before the first peer drains or closes"
    );
    assert!(fdpass::recv(unread.as_raw_fd()).unwrap().is_none());
}

// Loop 5: a child that writes without end is stopped at its limit, so its output never fills the disk.
#[test]
fn a_job_cannot_write_its_output_past_the_limit() {
    const CAP: u64 = 4096;
    let Some(abi) = landlock_abi() else {
        eprintln!("SKIP a_job_cannot_write_its_output_past_the_limit: this kernel has no Landlock that can deny a truncation");
        return;
    };
    let flood = || {
        let page = [7u8; CAP as usize];
        for _ in 0..4 {
            // SAFETY: page is a live buffer and OUTPUT_FD is the job's own output.
            unsafe { write(OUTPUT_FD, page.as_ptr().cast(), page.len()) };
        }
        CHILD_OK
    };
    let (requests, worker_end) = fdpass::pair().unwrap();
    let serving = std::thread::spawn(move || {
        serve(&worker_end, abi, &|_| {
            Some(Plan {
                limits: Limits {
                    file_size: CAP,
                    ..LIMITS
                },
                deadline: DEADLINE,
                work: Box::new(flood),
            })
        })
    });
    // SAFETY: the name is a NUL-terminated literal, and a non-negative result is a new descriptor.
    let output = unsafe {
        let raw = libc::memfd_create(c"flea-test".as_ptr(), 0);
        assert!(raw >= 0, "the test could not make a memfd");
        File::from_raw_fd(raw)
    };
    let input = File::open("/dev/null").unwrap();
    let (reply, theirs) = fdpass::pair().unwrap();
    let job = [input.as_raw_fd(), output.as_raw_fd(), theirs.as_raw_fd()];
    fdpass::send(requests.as_raw_fd(), &[0], &job).unwrap();
    drop(theirs);
    let verdict = fdpass::recv(reply.as_raw_fd()).unwrap().unwrap();
    assert_ne!(verdict.payload, [SUCCEEDED], "the kernel ended the job");
    assert_eq!(output.metadata().unwrap().len(), CAP);
    drop(requests);
    assert_eq!(serving.join().unwrap(), 0);
}
