// The image link's exit hook, on the stand-in workers the video link's tests build.
use super::*;
use crate::backend::workerlink::reap_tests::{
    answering, gated_jail, in_proc, release, sever_reply, until, zombie, LIMIT,
};
use std::process::ChildStdin;

fn link() -> (ImageWorkerLink, Arc<AtomicUsize>) {
    let spawns = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&spawns);
    let mut link = ImageWorkerLink::disabled();
    link.inner.lock().unwrap().state = State::Unstarted;
    link.spawner = Some(Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(answering())
    }));
    (link, spawns)
}

fn install(link: &ImageWorkerLink, jailed: crate::backend::jail::Jailed) -> OwnedFd {
    let (requests, theirs) = fdpass::pair().unwrap();
    let mut inner = link.inner.lock().unwrap();
    let generation = inner.next_gen;
    inner.next_gen += 1;
    inner.state = State::Running {
        jailed,
        requests,
        generation,
    };
    theirs
}

fn hook(link: &ImageWorkerLink) -> impl FnOnce(&Arc<AtomicSandboxPid>) + Send + 'static {
    settle_on_exit(Arc::downgrade(&link.inner), ImageWorkerLink::settle_exit)
}

fn start(link: &ImageWorkerLink, script: &str) -> (u32, ChildStdin, OwnedFd) {
    let (jailed, gate) = gated_jail(script, hook(link));
    let pid = jailed.child.id();
    (pid, gate, install(link, jailed))
}

#[test]
fn an_idle_exit_is_reaped_without_another_job_and_the_next_job_respawns() {
    let dir = TestDir::new("imgthumb-reap-idle");
    let input = dir.file("in.jpg", "jpeg-stub");
    let output = dir.file("out.png", "");
    let (link, spawns) = link();
    let (pid, gate, _theirs) = start(&link, "read _x; exit 0");
    assert!(link.is_running(), "a live worker was recycled");
    release(gate);
    until("the idle worker's recycle", || link.is_unstarted());
    assert!(!in_proc(pid), "the idle worker was left unreaped");
    assert_eq!(spawns.load(Ordering::SeqCst), 0);
    let ran = link.generate(&input, &output, 256, ImageFormat::Jpeg, LIMIT);
    assert!(matches!(ran, Some(Ran::Succeeded)));
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
    assert_eq!(link.generation(), Some(2));
}

#[test]
fn a_crash_is_reaped_and_retires_the_worker() {
    let (link, spawns) = link();
    let (pid, gate, _theirs) = start(&link, "read _x; exit 7");
    release(gate);
    until("the crashed worker's retirement", || link.is_gone());
    assert!(!in_proc(pid), "the crashed worker was left unreaped");
    assert_eq!(spawns.load(Ordering::SeqCst), 0);
}

#[test]
fn a_late_hook_never_touches_a_newer_worker() {
    let (link, _) = link();
    let newer = zombie();
    let (pid, own) = (newer.child.id(), Arc::clone(&newer.sandbox_pid));
    let _theirs = install(&link, newer);
    hook(&link)(&Arc::new(AtomicSandboxPid::pending()));
    assert!(link.is_running());
    assert!(
        in_proc(pid),
        "an older worker's hook reaped the newer worker"
    );
    hook(&link)(&own);
    assert!(link.is_unstarted());
    assert!(!in_proc(pid));
}

#[test]
fn a_job_in_flight_retries_after_a_clean_exit_and_falls_back_after_a_crash() {
    let dir = TestDir::new("imgthumb-reap-flight");
    let input = dir.file("in.jpg", "jpeg-stub");
    for (script, retried) in [("read _x; exit 0", true), ("read _x; exit 7", false)] {
        let output = dir.file("out.png", "");
        let (link, spawns) = link();
        let (_, gate, theirs) = start(&link, script);
        let ran = std::thread::scope(|scope| {
            let job = scope.spawn(|| link.generate(&input, &output, 256, ImageFormat::Jpeg, LIMIT));
            let request = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
            release(gate);
            until("the settle", || !link.is_running());
            sever_reply(request);
            job.join().unwrap()
        });
        assert_eq!(matches!(ran, Some(Ran::Succeeded)), retried, "{script}");
        assert_eq!(
            spawns.load(Ordering::SeqCst),
            usize::from(retried),
            "{script}"
        );
        assert_eq!(link.is_gone(), !retried, "{script}");
    }
}

#[test]
fn dropping_the_link_ends_the_worker_and_its_hook() {
    let (link, _) = link();
    let (pid, _gate, _theirs) = start(&link, "read _x; exit 0");
    let state = Arc::downgrade(&link.inner);
    drop(link);
    assert!(!in_proc(pid), "the dropped link left its worker");
    until("the hook's release of the link", || {
        state.strong_count() == 0
    });
}
