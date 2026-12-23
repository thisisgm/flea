// The exit hook reaps a worker that ends between jobs; the image link's twin tests borrow these stand-ins.
use super::*;
use crate::backend::{
    child::Ran,
    jail::{spawn_watched, SandboxPid},
    testdir::TestDir,
    thumbs::THUMB_SIZE,
    thumbworker::SUCCEEDED,
};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::process::ChildStdin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const SETTLED: Duration = Duration::from_secs(10);
pub(crate) const LIMIT: Duration = Duration::from_secs(10);

pub(crate) fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + SETTLED;
    while !done() {
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// Sample script: "read _x; exit 0". The shell holds the status fd until it exits, as bwrap does.
pub(crate) fn gated_jail(
    script: &str,
    on_exit: impl FnOnce(&Arc<AtomicSandboxPid>) + Send + 'static,
) -> (Jailed, ChildStdin) {
    let argv = ["/bin/sh", "-c", script].map(String::from);
    let setup = |cmd: &mut std::process::Command| {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
    };
    let mut jailed = spawn_watched(&argv, setup, on_exit).unwrap();
    let gate = jailed.child.stdin.take().unwrap();
    (jailed, gate)
}

// A newline rather than a close, which a parallel test's fork could hold open.
pub(crate) fn release(mut gate: ChildStdin) {
    gate.write_all(b"\n").unwrap();
}

// Shut down rather than closed, for the same reason.
pub(crate) fn sever_reply(request: fdpass::Received) {
    let reply = UnixStream::from(request.fds.into_iter().nth(2).unwrap());
    reply.shutdown(std::net::Shutdown::Both).unwrap();
}

pub(crate) fn in_proc(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

// A child that has exited and that nobody has reaped, so any try_wait on it would settle its link.
pub(crate) fn zombie() -> Jailed {
    let child = std::process::Command::new("true").spawn().unwrap();
    let stat = format!("/proc/{}/stat", child.id());
    until("the zombie", || {
        std::fs::read_to_string(&stat).unwrap().contains(") Z ")
    });
    Jailed {
        child,
        sandbox_pid: Arc::new(AtomicSandboxPid::pending()),
    }
}

// A worker that answers one job with a thumbnail.
pub(crate) fn answering() -> (Jailed, OwnedFd) {
    let (mine, theirs) = fdpass::pair().unwrap();
    std::thread::spawn(move || {
        let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
        fdpass::send_byte(&request.fds[2], SUCCEEDED).unwrap();
    });
    (zombie(), mine)
}

fn link() -> (WorkerLink, Arc<AtomicUsize>) {
    let spawns = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&spawns);
    let link = WorkerLink {
        state: Arc::new(Mutex::new(State::Unstarted)),
        image: crate::backend::imgthumb::link::ImageWorkerLink::disabled(),
        spawner: Some(Box::new(move || {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(answering())
        })),
    };
    (link, spawns)
}

// Installs a gated worker under the lock, as send does; answers its pid, its gate and the worker's socket end.
fn start(link: &WorkerLink, script: &str) -> (u32, ChildStdin, OwnedFd) {
    let mut state = link.state.lock().unwrap();
    let hook = settle_on_exit(Arc::downgrade(&link.state), WorkerLink::settle_exit);
    let (jailed, gate) = gated_jail(script, hook);
    let (mine, theirs) = fdpass::pair().unwrap();
    let pid = jailed.child.id();
    *state = State::Running {
        jailed,
        requests: Arc::new(mine),
    };
    (pid, gate, theirs)
}

fn unstarted(link: &WorkerLink) -> bool {
    matches!(*link.state.lock().unwrap(), State::Unstarted)
}

fn gone(link: &WorkerLink) -> bool {
    matches!(*link.state.lock().unwrap(), State::Gone)
}

#[test]
fn an_idle_exit_is_reaped_without_another_job_and_the_next_job_respawns() {
    let dir = TestDir::new("worker-reap-idle");
    let input = dir.file("clip.mp4", "video");
    let output = dir.file("out.png", "");
    let (link, spawns) = link();
    let (pid, gate, _theirs) = start(&link, "read _x; exit 0");
    assert!(!unstarted(&link), "a live worker was recycled");
    release(gate);
    until("the idle worker's recycle", || unstarted(&link));
    assert!(!in_proc(pid), "the idle worker was left unreaped");
    assert_eq!(spawns.load(Ordering::SeqCst), 0);
    let ran = link.generate(&input, &output, THUMB_SIZE, false, LIMIT, None);
    assert!(matches!(ran, Ok(Some(Ran::Succeeded))));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
}

#[test]
fn a_crash_is_reaped_and_retires_the_worker() {
    let (link, spawns) = link();
    let (pid, gate, _theirs) = start(&link, "read _x; exit 7");
    release(gate);
    until("the crashed worker's retirement", || gone(&link));
    assert!(!in_proc(pid), "the crashed worker was left unreaped");
    assert!(!link.may_accept());
    assert_eq!(spawns.load(Ordering::SeqCst), 0);
}

// The status pipe closes long before the exit here, so the hook is between retries while the link is used.
#[test]
fn the_link_stays_free_while_the_hook_waits_for_the_exit() {
    let (link, _) = link();
    let (pid, gate, _theirs) = start(&link, "exec 7>&-; read _x; exit 0");
    until("the status pipe's close", || {
        let State::Running { jailed, .. } = &*link.state.lock().unwrap() else {
            panic!("a live worker was settled");
        };
        jailed.sandbox_pid.load(Ordering::SeqCst) == SandboxPid::ExitedWithoutPid
    });
    for _ in 0..10 {
        let began = Instant::now();
        assert!(!unstarted(&link));
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "the hook slept on the link's lock"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    release(gate);
    until("the late exit's recycle", || unstarted(&link));
    assert!(!in_proc(pid));
}

#[test]
fn a_late_hook_never_touches_a_newer_worker() {
    let (link, _) = link();
    let newer = zombie();
    let (pid, own) = (newer.child.id(), Arc::clone(&newer.sandbox_pid));
    let (mine, _theirs) = fdpass::pair().unwrap();
    *link.state.lock().unwrap() = State::Running {
        jailed: newer,
        requests: Arc::new(mine),
    };
    let hook = || settle_on_exit(Arc::downgrade(&link.state), WorkerLink::settle_exit);
    hook()(&Arc::new(AtomicSandboxPid::pending()));
    assert!(matches!(*link.state.lock().unwrap(), State::Running { .. }));
    assert!(
        in_proc(pid),
        "an older worker's hook reaped the newer worker"
    );
    hook()(&own);
    assert!(unstarted(&link));
    assert!(!in_proc(pid));
}

// The hook settles the state before the job's reply closes, so the job must still retry or fall back.
#[test]
fn a_job_in_flight_retries_after_a_clean_exit_and_falls_back_after_a_crash() {
    let dir = TestDir::new("worker-reap-flight");
    let input = dir.file("clip.mp4", "video");
    for (script, retried) in [("read _x; exit 0", true), ("read _x; exit 7", false)] {
        let output = dir.file("out.png", "");
        let (link, spawns) = link();
        let (_, gate, theirs) = start(&link, script);
        let ran = std::thread::scope(|scope| {
            let job =
                scope.spawn(|| link.generate(&input, &output, THUMB_SIZE, false, LIMIT, None));
            let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
            release(gate);
            until("the settle", || unstarted(&link) || gone(&link));
            sever_reply(request);
            job.join().unwrap()
        });
        assert_eq!(matches!(ran, Ok(Some(Ran::Succeeded))), retried, "{script}");
        assert_eq!(
            spawns.load(Ordering::SeqCst),
            usize::from(retried),
            "{script}"
        );
        assert_eq!(gone(&link), !retried, "{script}");
    }
}
