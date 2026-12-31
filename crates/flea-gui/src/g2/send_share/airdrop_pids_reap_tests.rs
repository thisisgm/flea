//! Synchronized Run/ChildGuard cleanup and zero post-reap signal verification for AirDrop PID tests.
use super::*;

struct RunWorkerGuard {
    run: Held,
    worker: Option<std::thread::JoinHandle<Option<std::process::ExitStatus>>>,
}

impl RunWorkerGuard {
    fn new(run: Held, worker: std::thread::JoinHandle<Option<std::process::ExitStatus>>) -> Self {
        Self {
            run,
            worker: Some(worker),
        }
    }

    fn join_reaped(&mut self) -> Option<std::process::ExitStatus> {
        self.worker
            .take()
            .expect("worker handle present")
            .join()
            .expect("wait_and_reap worker joined")
    }

    // Signals only through the Run mutex (no raw numeric PID after reap) and joins the waiter.
    fn force_cleanup(&mut self) -> Option<std::process::ExitStatus> {
        force_kill(&self.run);
        self.worker
            .take()
            .and_then(|worker| worker.join().ok())
            .flatten()
    }
}

impl Drop for RunWorkerGuard {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.force_cleanup();
        }
    }
}

struct GatedLease {
    gate_rx: std::sync::mpsc::Receiver<()>,
    done_tx: std::sync::mpsc::Sender<()>,
}

impl Drop for GatedLease {
    fn drop(&mut self) {
        let _ = self.gate_rx.recv_timeout(Duration::from_secs(5));
        let _ = self.done_tx.send(());
    }
}

#[test]
fn l8_late_spawn_after_close_grace_escalates_to_sigkill() {
    for fallback in [false, true] {
        let mut pids = Pids::default();
        let run = pids.claim(Proc::Radio, 1);
        let (send, let_go) = std::sync::mpsc::channel();
        pids.close_within(Duration::from_millis(100), move || {
            Lease(send, "/nonexistent".into())
        });
        std::thread::sleep(Duration::from_millis(200));

        let child = term_ignoring_shell();
        let pid = child.id();
        if fallback {
            started_fallback(&run, pid);
        } else {
            started(&run, pid);
        }

        // Exercise real wait_and_reap concurrently while close_within waits on gone(&run).
        let worker_run = run.clone();
        let mut guard = RunWorkerGuard::new(
            run.clone(),
            std::thread::spawn(move || {
                let mut child = child;
                wait_and_reap_status(&worker_run, child.child_mut())
            }),
        );

        let released = let_go.recv_timeout(Duration::from_secs(3));
        let status = if released.is_err() {
            guard.force_cleanup()
        } else {
            guard.join_reaped()
        };
        let exited = is_exited(&run);
        // SAFETY: kill(pid, 0) checks liveness only and sends no signal.
        let alive = unsafe { kill(pid as i32, 0) == 0 };
        assert!(!alive, "fallback={fallback}: fixture shell survived reap");
        assert!(
            released.is_ok(),
            "fallback={fallback}: radio lock must release after late-spawned child is SIGKILLed"
        );
        assert_eq!(status.and_then(|s| s.signal()), Some(SIGKILL));
        assert!(exited, "fallback={fallback}: run must be marked exited");
    }
}

#[test]
fn l8_delayed_lease_drop_after_reap_emits_zero_signals() {
    for fallback in [false, true] {
        let mut pids = Pids::default();
        let run = pids.claim(Proc::Radio, 1);
        let (gate_tx, gate_rx) = std::sync::mpsc::channel();
        let (done_tx, let_go) = std::sync::mpsc::channel();
        pids.close_within(Duration::from_millis(80), move || GatedLease {
            gate_rx,
            done_tx,
        });
        std::thread::sleep(Duration::from_millis(140));

        let child = term_ignoring_shell();
        let pid = child.id();
        if fallback {
            started_fallback(&run, pid);
        } else {
            started(&run, pid);
        }

        let worker_run = run.clone();
        let mut guard = RunWorkerGuard::new(
            run.clone(),
            std::thread::spawn(move || {
                let mut child = child;
                wait_and_reap_status(&worker_run, child.child_mut())
            }),
        );

        // Wait until the concurrent waiter has reaped the child while GatedLease drop is still blocked.
        let waited = Instant::now();
        while !is_exited(&run) && waited.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            is_exited(&run),
            "fallback={fallback}: waiter did not reap escalated child"
        );

        // Record any signal emitted on the test thread after the waiter has reaped the child.
        let post_reap_signals = Arc::new(Mutex::new(Vec::new()));
        let recorded = post_reap_signals.clone();
        let _hook = set_signal_hook(move |pidfd, raw_pid, signum| {
            recorded.lock().unwrap().push((pidfd, raw_pid, signum));
        });

        let released = let_go.recv_timeout(Duration::from_millis(50));
        assert!(
            released.is_err(),
            "fallback={fallback}: lease drop should still be gated past recv_timeout"
        );
        let status = guard.force_cleanup();
        drop(guard);
        drop(gate_tx);
        assert!(
            let_go.recv_timeout(Duration::from_secs(3)).is_ok(),
            "fallback={fallback}: gated lease must finish dropping once released"
        );
        assert!(
            post_reap_signals.lock().unwrap().is_empty(),
            "fallback={fallback}: cleanup after waiter reap emitted post-reap signals: {:?}",
            *post_reap_signals.lock().unwrap()
        );
        assert_eq!(status.and_then(|s| s.signal()), Some(SIGKILL));
        // SAFETY: kill(pid, 0) checks liveness only and sends no signal.
        let alive = unsafe { kill(pid as i32, 0) == 0 };
        assert!(!alive, "fallback={fallback}: fixture shell survived reap");
    }
}
