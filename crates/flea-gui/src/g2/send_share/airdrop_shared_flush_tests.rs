use super::super::super::airdrop::Proc;
use super::super::super::airdrop_pids::{force_kill, reaped, started, wait_and_reap_status, Pids};
use super::super::*;
use super::dir;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

struct GatedOwner {
    root: PathBuf,
    owner: Shared,
    peer: Shared,
    gate_tx: Option<std::sync::mpsc::Sender<()>>,
    wrote_rx: std::sync::mpsc::Receiver<()>,
    writer: Option<std::thread::JoinHandle<()>>,
}

impl GatedOwner {
    fn new(tag: &str) -> Self {
        let root = dir(tag);
        let (mut owner, peer) = (Shared::queued(root.clone()), Shared::at(root.clone()));
        owner.offer(owner.probe().claim());
        assert!(owner.adopt("Old Card", "", None));
        owner.publish(Radio::On, "Old Card", "", None);
        let (write_dir, queued_writes) = owner.writes().expect("queued state writes");
        let (io_done, io_next) = async_channel::bounded::<()>(1);
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let (wrote_tx, wrote_rx) = std::sync::mpsc::channel::<()>();
        owner.io = Some(io_next);
        let writer = std::thread::spawn(move || {
            let _ = gate_rx.recv();
            for write in queued_writes {
                write.run(&write_dir);
            }
            let _ = wrote_tx.send(());
            drop(io_done);
        });
        owner.publish(Radio::On, "Old Card Updated", "", None);
        Self {
            root,
            owner,
            peer,
            gate_tx: Some(gate_tx),
            wrote_rx,
            writer: Some(writer),
        }
    }

    fn release_writer(&mut self) {
        self.gate_tx.take();
        self.wrote_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("in-flight writer finished");
        if let Some(writer) = self.writer.take() {
            writer.join().unwrap();
        }
    }

    fn claim_new_card(&mut self) {
        let started = Instant::now();
        let mut claimed = false;
        while started.elapsed() < Duration::from_secs(5) {
            if self.peer.claim("New Card") {
                claimed = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(claimed, "peer must acquire lock");
        let seen = Shared::at(self.root.clone()).probe().seen();
        assert_eq!(seen.card, "New Card", "late write overwrote peer");
        self.peer.release();
    }
}

impl Drop for GatedOwner {
    fn drop(&mut self) {
        self.gate_tx.take();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if self.root.is_absolute() && self.root.join(".flea-test-sandbox").is_file() {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[test]
fn l8_let_go_waits_for_queued_state_writes_before_releasing_lock() {
    let mut fx = GatedOwner::new("l6-order");
    let radio = fx.owner.let_go();
    let held = radio.announced();
    drop(held);
    assert!(
        fx.peer.probe().claim().is_none(),
        "lock was released while a queued Write::State was still in flight"
    );
    fx.release_writer();
    fx.claim_new_card();
}

#[test]
fn l8_let_go_keeps_lock_on_flush_spawn_error_until_writes_and_run_finish() {
    for release_writer_first in [true, false] {
        let tag = if release_writer_first {
            "l6-err-w"
        } else {
            "l6-err-r"
        };
        let mut fx = GatedOwner::new(tag);
        let mut radio = fx.owner.let_go();
        let triggered = Arc::new(AtomicBool::new(false));
        radio.fail_flush_spawn(triggered.clone());

        let mut pids = Pids::default();
        let run = pids.claim(Proc::Radio, 1);
        pids.close(move || radio.announced());

        let started = Instant::now();
        while !triggered.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(triggered.load(Ordering::SeqCst), "flush spawn error missed");
        assert!(fx.peer.probe().claim().is_none(), "lock dropped early");
        if release_writer_first {
            fx.release_writer();
            assert!(fx.peer.probe().claim().is_none(), "lock dropped on run");
            reaped(&run);
        } else {
            reaped(&run);
            std::thread::sleep(Duration::from_millis(60));
            assert!(fx.peer.probe().claim().is_none(), "lock dropped on write");
            fx.release_writer();
        }
        fx.claim_new_card();
    }
}

fn pump_until(
    cx: &mut gpui::TestAppContext,
    limit: Duration,
    mut ready: impl FnMut() -> bool,
) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        cx.run_until_parked();
        if ready() {
            return true;
        }
        cx.advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(10));
    }
    cx.run_until_parked();
    ready()
}

struct TermIgnoringChild(Option<std::process::Child>);

impl TermIgnoringChild {
    fn spawn() -> Self {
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
        Self(Some(child))
    }

    fn id(&self) -> u32 {
        self.0.as_ref().expect("live test child").id()
    }

    fn child_mut(&mut self) -> &mut std::process::Child {
        self.0.as_mut().expect("live test child")
    }
}

impl Drop for TermIgnoringChild {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[gpui::test]
fn l8_reaper_and_flush_spawn_failure_fall_back_to_background_executor_for_both_orders(
    cx: &mut gpui::TestAppContext,
) {
    cx.scheduler().allow_parking();
    let executor = cx.background_executor().clone();
    for release_writer_first in [true, false] {
        let tag = if release_writer_first {
            "l6-reap-exec-w"
        } else {
            "l6-reap-exec-r"
        };
        let mut fx = GatedOwner::new(tag);
        fx.owner.executor = Some(executor.clone());
        let mut radio = fx.owner.let_go();
        let flush_failed = Arc::new(AtomicBool::new(false));
        let reap_failed = Arc::new(AtomicBool::new(false));
        radio.fail_flush_spawn(flush_failed.clone());

        let mut pids = Pids::default();
        pids.fail_reap_spawn(reap_failed.clone());
        let run = pids.claim(Proc::Radio, 1);
        let close_started = Instant::now();
        pids.close_with_executor(radio.executor(), move || radio.announced());
        assert!(
            close_started.elapsed() < Duration::from_millis(100),
            "reaper fallback to BackgroundExecutor must not block caller"
        );
        assert!(
            reap_failed.load(Ordering::SeqCst),
            "injected reaper spawn failure must execute"
        );
        assert!(
            pump_until(cx, Duration::from_secs(3), || {
                flush_failed.load(Ordering::SeqCst)
            }),
            "BackgroundExecutor reaper fallback must invoke radio.announced() and hit flush fallback"
        );
        assert!(
            fx.peer.probe().claim().is_none(),
            "lock released while both writer and run were active under dual spawn failure"
        );

        if release_writer_first {
            fx.release_writer();
        } else {
            reaped(&run);
        }
        for _ in 0..5 {
            cx.advance_clock(Duration::from_millis(20));
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            fx.peer.probe().claim().is_none(),
            "lock released while peer resource still active (writer_first={release_writer_first})"
        );
        if release_writer_first {
            reaped(&run);
        } else {
            fx.release_writer();
        }

        assert!(
            pump_until(cx, Duration::from_secs(5), || fx.peer.claim("New Card")),
            "peer must acquire lock after dual fallback completes"
        );
        let seen = Shared::at(fx.root.clone()).probe().seen();
        assert_eq!(seen.card, "New Card", "late write overwrote peer");
        fx.peer.release();
    }
}

struct RunWorkerGuard {
    run: super::super::super::airdrop_pids::Held,
    reap_gate: Option<std::sync::mpsc::Sender<()>>,
    worker: Option<std::thread::JoinHandle<Option<std::process::ExitStatus>>>,
}

impl RunWorkerGuard {
    fn finish(&mut self, fallback: bool) -> (bool, Option<std::process::ExitStatus>) {
        use super::super::super::airdrop_pids::tests::{is_exited, process_has_exited};
        let exited = if fallback {
            is_exited(&self.run)
        } else {
            process_has_exited(&self.run)
        };
        if !exited {
            force_kill(&self.run);
        }
        self.reap_gate.take();
        let status = self
            .worker
            .take()
            .and_then(|worker| worker.join().ok())
            .flatten();
        (exited, status)
    }
}

impl Drop for RunWorkerGuard {
    fn drop(&mut self) {
        self.reap_gate.take();
        if self.worker.is_some() {
            let _ = self.finish(false);
        }
    }
}

#[gpui::test]
fn l8_reaper_spawn_failure_still_escalates_sigterm_ignoring_run_on_executor(
    cx: &mut gpui::TestAppContext,
) {
    use super::super::super::airdrop_pids::{
        started_fallback,
        tests::{has_pidfd, is_exited},
    };
    cx.scheduler().allow_parking();
    let executor = cx.background_executor().clone();
    for fallback in [false, true] {
        let mut fx = GatedOwner::new(if fallback {
            "l6-reap-fb"
        } else {
            "l6-reap-esc"
        });
        fx.owner.executor = Some(executor.clone());
        let mut radio = fx.owner.let_go();
        let flush_failed = Arc::new(AtomicBool::new(false));
        let reap_failed = Arc::new(AtomicBool::new(false));
        radio.fail_flush_spawn(flush_failed.clone());

        let mut pids = Pids::default();
        pids.fail_reap_spawn(reap_failed.clone());
        let run = pids.claim(Proc::Radio, 1);
        let child = TermIgnoringChild::spawn();
        if fallback {
            started_fallback(&run, child.id());
        } else {
            started(&run, child.id());
        }

        // Gate the waiter before child.wait() on pidfd kernels to prove release works before waiter reap.
        let gate_waiter = !fallback && has_pidfd(&run);
        let (reap_gate_tx, reap_gate_rx) = std::sync::mpsc::channel::<()>();
        let worker_run = run.clone();
        let mut worker_guard = RunWorkerGuard {
            run: run.clone(),
            reap_gate: gate_waiter.then_some(reap_gate_tx),
            worker: Some(std::thread::spawn(move || {
                let mut child = child;
                if gate_waiter {
                    let _ = reap_gate_rx.recv_timeout(Duration::from_secs(5));
                }
                wait_and_reap_status(&worker_run, child.child_mut())
            })),
        };

        pids.close_within_with_executor(Duration::from_millis(120), radio.executor(), move || {
            radio.announced()
        });
        assert!(reap_failed.load(Ordering::SeqCst));
        assert!(pump_until(cx, Duration::from_secs(3), || {
            flush_failed.load(Ordering::SeqCst)
        }));
        fx.release_writer();
        cx.run_until_parked();
        assert!(
            fx.peer.probe().claim().is_none(),
            "fallback={fallback}: lock must stay held while run is alive"
        );

        let claimed = pump_until(cx, Duration::from_secs(5), || fx.peer.claim("New Card"));
        if gate_waiter {
            assert!(!is_exited(&run), "pidfd waiter gate must still be held");
        }
        let (exited_at_release, status) = worker_guard.finish(fallback);
        assert!(
            claimed,
            "fallback={fallback}: reaper fallback did not release"
        );
        assert!(
            exited_at_release,
            "fallback={fallback}: child had not exited"
        );
        assert_eq!(status.and_then(|s| s.signal()), Some(9));
        assert!(
            is_exited(&run),
            "fallback={fallback}: waiter did not mark exited"
        );
        assert_eq!(Shared::at(fx.root.clone()).probe().seen().card, "New Card");
        fx.peer.release();
    }
}
