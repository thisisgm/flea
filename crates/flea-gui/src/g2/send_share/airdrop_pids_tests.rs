use super::*;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};

// A run of our own to signal: the test never names a pid it did not start.
fn sleeper() -> std::process::Child {
    Command::new("sleep")
        .arg("30")
        .stdin(Stdio::null())
        .spawn()
        .expect("sleep starts")
}

// Waits for the run to end, at most five seconds, so a missed signal fails rather than hangs.
fn ended_by(child: &mut std::process::Child) -> Option<i32> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if let Some(status) = child.try_wait().expect("the child can be waited on") {
            return status.signal();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[test]
fn an_exit_from_a_run_already_replaced_keeps_the_current_runs_pid() {
    let mut child = sleeper();
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Radio, 2), child.id());
    pids.ended(Proc::Radio, 1);
    pids.stop(Proc::Radio);
    assert_eq!(
        ended_by(&mut child),
        Some(SIGTERM),
        "the current run is still signalled"
    );
}

#[test]
fn a_run_whose_exit_was_heard_is_never_signalled() {
    let mut child = sleeper();
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Receive, 3), child.id());
    pids.ended(Proc::Receive, 3);
    pids.stop(Proc::Receive);
    std::thread::sleep(Duration::from_millis(300));
    let alive = child
        .try_wait()
        .expect("the child can be waited on")
        .is_none();
    let _ = child.kill();
    let _ = child.wait();
    assert!(alive, "stop signalled a pid whose exit was already heard");
}

#[test]
fn a_window_closing_with_airdrop_on_terminates_every_held_run() {
    let (mut radio, mut receive) = (sleeper(), sleeper());
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Radio, 1), radio.id());
    started(&pids.claim(Proc::Receive, 1), receive.id());
    drop(pids);
    assert_eq!(ended_by(&mut radio), Some(SIGTERM));
    assert_eq!(ended_by(&mut receive), Some(SIGTERM));
}

#[test]
fn a_run_stopped_before_its_thread_spawned_it_is_terminated_once_it_starts() {
    let mut pids = Pids::default();
    let run = pids.claim(Proc::Radio, 4);
    pids.stop(Proc::Radio);
    let mut child = sleeper();
    started(&run, child.id());
    assert_eq!(ended_by(&mut child), Some(SIGTERM));
}

#[test]
fn a_window_closing_before_a_run_started_still_terminates_it() {
    let mut pids = Pids::default();
    let run = pids.claim(Proc::Browse, 1);
    drop(pids);
    let mut child = sleeper();
    started(&run, child.id());
    assert_eq!(ended_by(&mut child), Some(SIGTERM));
}

// A stand-in radio in a marked root: on SIGTERM it takes `secs` to give Wi-Fi back, then writes `gave-back`.
fn slow_radio(tag: &str, secs: &str) -> (std::path::PathBuf, std::process::Child) {
    let root = std::env::temp_dir().join(format!("flea-pids-{tag}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    let done = root.join("gave-back");
    let script = format!(
        "trap 'sleep {secs}; echo yes > \"{}\"; exit 0' TERM; echo up > \"{}\"; while :; do sleep 0.05; done",
        done.display(),
        root.join("up").display()
    );
    let child = Command::new("sh")
        .args(["-c", &script])
        .stdin(Stdio::null())
        .spawn()
        .expect("sh starts");
    let started = Instant::now();
    while !root.join("up").exists() && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    (root, child)
}

// Stands in for the machine's radio lock: it says when it is let go.
struct Lease(std::sync::mpsc::Sender<bool>, std::path::PathBuf);
impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.0.send(self.1.join("gave-back").exists());
    }
}

// Closes the window's runs and reads how long that took and whether Wi-Fi was back when the lock went.
fn closed(pids: &mut Pids, root: &std::path::Path) -> (Duration, bool) {
    let (send, let_go) = std::sync::mpsc::channel();
    let lease = Lease(send, root.to_owned());
    let started = Instant::now();
    pids.close(move || lease);
    let held = started.elapsed();
    let back = let_go.recv_timeout(Duration::from_secs(20));
    (held, back.expect("the lock is let go once the CLI exits"))
}

#[test]
fn l8_a_closing_window_goes_at_once_and_its_lock_waits_for_wifi() {
    let (root, mut radio) = slow_radio("close", "1.5");
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Radio, 1), radio.id());
    let (held, gave_back) = closed(&mut pids, &root);
    let _ = radio.wait();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        held < Duration::from_secs(1),
        "the UI thread waited {held:?}"
    );
    assert!(
        gave_back,
        "the lock went before the radio's teardown finished"
    );
}

#[test]
fn l8_a_radio_already_stopping_still_holds_the_lock_of_a_closing_window() {
    let (root, mut radio) = slow_radio("stopping", "1.5");
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Radio, 1), radio.id());
    pids.stop(Proc::Radio);
    let (held, gave_back) = closed(&mut pids, &root);
    let _ = radio.wait();
    let _ = std::fs::remove_dir_all(&root);
    assert!(
        held < Duration::from_secs(1),
        "the UI thread waited {held:?}"
    );
    assert!(gave_back, "a stopping radio was forgotten by the close");
}

#[test]
fn l8_a_wedged_child_ignoring_sigterm_is_force_killed_and_lock_released() {
    let mut child = Command::new("sh")
        .args([
            "-c",
            "trap '' TERM; echo ready; while :; do sleep 0.05; done",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh starts");
    let mut ready = [0u8; 6];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();
    let mut pids = Pids::default();
    started(&pids.claim(Proc::Radio, 1), child.id());
    let (send, let_go) = std::sync::mpsc::channel();
    let started_at = Instant::now();
    pids.close_within(Duration::from_millis(250), move || {
        Lease(send, "/nonexistent".into())
    });
    assert!(
        started_at.elapsed() < Duration::from_secs(1),
        "close_within must not block the caller"
    );
    assert!(
        let_go.recv_timeout(Duration::from_secs(5)).is_ok(),
        "radio lock must be released once SIGKILL ends the wedged child"
    );
    assert_eq!(ended_by(&mut child), Some(SIGKILL));
}

#[test]
fn l8_a_window_without_runs_lets_its_lock_go_before_close_returns() {
    let (send, let_go) = std::sync::mpsc::channel();
    Pids::default().close(move || Lease(send, "/nonexistent".into()));
    assert_eq!(let_go.try_recv(), Ok(false));
}

#[test]
fn l8_a_run_past_the_last_slot_is_refused_not_dropped_unseen() {
    let slots = [const { AtomicI32::new(-1) }; 2];
    assert!(track(&slots, 7) && track(&slots, 8));
    assert!(!track(&slots, 9));
    slots[0].store(-1, Ordering::SeqCst);
    assert!(track(&slots, 9), "a freed slot is used again");
}

// Runs only as the child of the next test: holds a slow radio, then SIGTERMs itself.
#[test]
fn sigterm_child() {
    let Some(root) = std::env::var_os("FLEA_PIDS_SIGTERM_ROOT") else {
        return;
    };
    let mut pids = Pids::default();
    let pid: u32 = std::fs::read_to_string(std::path::Path::new(&root).join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    started(&pids.claim(Proc::Radio, 1), pid);
    // SAFETY: the test process signals itself; the handler started() installed answers it.
    unsafe { raise(SIGTERM) };
    unreachable!("SIGTERM's default action ends the process once cli is down");
}

#[test]
fn flea_killed_by_sigterm_waits_for_cli_to_give_wifi_back_then_dies_by_it() {
    let (root, mut radio) = slow_radio("sigterm", "0.4");
    std::fs::write(root.join("pid"), radio.id().to_string()).unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "g2::send_share::airdrop_pids::tests::sigterm_child",
            "--test-threads=1",
        ])
        .env("FLEA_PIDS_SIGTERM_ROOT", &root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    let gave_back = root.join("gave-back").exists();
    let _ = radio.kill();
    let _ = radio.wait();
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(status.signal(), Some(SIGTERM), "{status:?}");
    assert!(gave_back, "Flea died before the radio gave Wi-Fi back");
}

// Forcing the pid's reuse needs its own pid namespace (`unshare -Urpf --mount-proc`); elsewhere it checks the Stop alone.
#[test]
fn a_stop_after_the_reap_never_signals_the_pids_next_owner() {
    let mut pids = Pids::default();
    let run = pids.claim(Proc::Browse, 1);
    let mut gone = Command::new("true").stdin(Stdio::null()).spawn().unwrap();
    let pid = gone.id();
    started(&run, pid);
    // The Stop lands after the kernel reaped the run and before its thread calls reaped(), where only the pidfd guards.
    gone.wait().unwrap();
    let reused = std::fs::write("/proc/sys/kernel/ns_last_pid", (pid - 1).to_string()).is_ok();
    let mut victim = sleeper();
    if reused {
        assert_eq!(victim.id(), pid, "the kernel handed the reaped pid on");
    }
    pids.stop(Proc::Browse);
    std::thread::sleep(Duration::from_millis(300));
    let alive = victim.try_wait().unwrap().is_none();
    let _ = victim.kill();
    let _ = victim.wait();
    assert!(
        alive,
        "a process holding pid {pid} after the reap was signalled"
    );
    reaped(&run);
    let held = run.lock().unwrap();
    assert!(
        held.pidfd.is_none() && held.pid.is_none(),
        "the reap leaves nothing a later Stop could signal"
    );
}

#[test]
fn l8_late_spawn_after_close_grace_escalates_to_sigkill() {
    let mut pids = Pids::default();
    let run = pids.claim(Proc::Radio, 1);
    let (send, let_go) = std::sync::mpsc::channel();
    pids.close_within(Duration::from_millis(100), move || {
        Lease(send, "/nonexistent".into())
    });

    // Let the close grace elapse while the child has not yet finished spawning.
    std::thread::sleep(Duration::from_millis(200));

    let mut child = Command::new("sh")
        .args([
            "-c",
            "trap '' TERM; echo ready; while :; do sleep 0.05; done",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("sh starts");
    let mut ready = [0u8; 6];
    std::io::Read::read_exact(child.stdout.as_mut().unwrap(), &mut ready).unwrap();

    // Recording the late spawn after close grace must escalate directly to SIGKILL.
    started(&run, child.id());
    assert!(
        let_go.recv_timeout(Duration::from_secs(3)).is_ok(),
        "radio lock must be released after late-spawned child is SIGKILLed"
    );
    assert_eq!(ended_by(&mut child), Some(SIGKILL));
}

pub(in super::super) fn held_run(pids: &Pids, proc: Proc) -> Option<Held> {
    pids.0[proc as usize].as_ref().map(|(_, run)| run.clone())
}

pub(in super::super) fn force_pid_fallback(run: &Held, pid: u32) {
    let mut guard = run.lock().unwrap();
    if let Some(fd) = guard.pidfd.take() {
        forget(fd);
    }
    guard.pid = Some(pid);
}

pub(in super::super) fn is_exited(run: &Held) -> bool {
    let guard = run.lock().unwrap();
    guard.exited && guard.pid.is_none()
}
