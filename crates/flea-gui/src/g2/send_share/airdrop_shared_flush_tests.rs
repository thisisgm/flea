use super::super::super::airdrop::Proc;
use super::super::super::airdrop_pids::{reaped, Pids};
use super::super::*;
use super::dir;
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
        assert!(
            claimed,
            "peer must acquire lock once writes and runs finish"
        );
        let seen = Shared::at(self.root.clone()).probe().seen();
        assert_eq!(
            seen.card, "New Card",
            "late owner state write overwrote peer"
        );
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
        assert!(
            triggered.load(Ordering::SeqCst),
            "injected flush-thread spawn failure never executed"
        );
        assert!(
            fx.peer.probe().claim().is_none(),
            "lock released on flush-thread spawn error while writer and run were both active"
        );
        if release_writer_first {
            fx.release_writer();
            assert!(
                fx.peer.probe().claim().is_none(),
                "lock released after writer finished while live run was still active"
            );
            reaped(&run);
        } else {
            reaped(&run);
            std::thread::sleep(Duration::from_millis(60));
            assert!(
                fx.peer.probe().claim().is_none(),
                "lock released after run exited while queued state write was still gated"
            );
            fx.release_writer();
        }
        fx.claim_new_card();
    }
}
