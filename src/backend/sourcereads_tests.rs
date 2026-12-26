use super::*;
use crate::backend::collide::Policy;
use crate::backend::iomount::{is_stuck, mark_stuck, test_hold_body, STUCK_TTL};
use crate::backend::menu_actions::remote::test_seams::HoldGuard;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn shares(body: &mut String, folder: &Path, device: &str) {
    body.push_str(&format!("30 1 {device} / {} rw - fuse.sshfs sshfs rw\n", folder.display()));
}

fn copy(id: usize, from: &Path, shown: Selected, to: &Path, cancel: &Arc<AtomicBool>) -> (usize, usize, bool) {
    let (tx, rx) = channel();
    let checks = TransferChecks { selection: Some(vec![shown]), destination: None, collision: Policy::default() };
    run_transfer_checked(id, false, vec![from.to_str().unwrap().into()], to.to_path_buf(), Arc::clone(cancel), tx, checks);
    rx.iter().find_map(|message| match message {
        OpMsg::TransferDone { ok, failed, cancelled, .. } => Some((ok, failed, cancelled)),
        _ => None,
    }).expect("the copy ends")
}

fn soon(reached: impl Fn() -> bool) -> bool {
    let limit = Instant::now() + Duration::from_secs(2);
    while Instant::now() < limit {
        if reached() {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

fn gone(mount: &Path) -> bool {
    soon(|| !servers().keys().any(|key| key.0 == mount))
}

#[test]
fn a_dozen_cancelled_copies_hold_one_reader_and_write_nothing_later() {
    let dir = TestDir::new("silent-source");
    let (share, dest) = (dir.dir("share"), dir.dir("dest"));
    let (remote, local) = (dir.file("share/data.txt", "remote"), dir.file("local.txt", "local"));
    let mut body = "1 0 8:1 / / rw - ext4 /dev/a rw\n".to_string();
    shares(&mut body, &share, "0:4501");
    let _body = test_hold_body(body);
    let shown = Selected::inspect(remote.to_str().unwrap()).unwrap();
    let (hold, hits, started, _release) = HoldGuard::install(remote.clone(), Some(share.clone()));
    for id in 1..=12 {
        let cancel = Arc::new(AtomicBool::new(false));
        let (trigger, at) = (Arc::clone(&cancel), share.clone());
        let press = std::thread::spawn(move || {
            let asked = soon(|| servers().iter().any(|(mount, server)| mount.0 == at && server.owed >= id));
            trigger.store(true, Ordering::SeqCst);
            assert!(asked, "look {id} never reached the reader");
        });
        assert_eq!(copy(id, &remote, shown.clone(), &dest, &cancel), (0, 0, true), "copy {id}");
        press.join().unwrap();
    }
    started.recv().unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "only the first look reached the server");
    // A copy between local folders never meets the held reader.
    let near = Selected::inspect(local.to_str().unwrap()).unwrap();
    assert_eq!(copy(13, &local, near, &dest, &Arc::default()), (1, 0, false));
    drop(hold);
    assert!(gone(&share), "the reader leaves once the look returned");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "looks whose copy was cancelled are never taken");
    assert!(!dest.join("data.txt").exists());
    assert_eq!(copy(14, &remote, shown, &dest, &Arc::default()), (1, 0, false));
    assert_eq!(std::fs::read_to_string(dest.join("data.txt")).unwrap(), "remote");
}

#[test]
fn a_mark_set_by_another_request_changes_nothing_for_a_batch() {
    let dir = TestDir::new("foreign-mark");
    let share = dir.dir("share");
    let file = dir.file("share/a", "a");
    let mut body = String::new();
    shares(&mut body, &share, "0:4502");
    let mut reads = SourceReads::new(Arc::new(MountTable::parse(&body)));
    let running = || false;
    let stops: [Option<&dyn Fn() -> bool>; 4] = [None, None, Some(&running), Some(&running)];
    for stop in stops {
        mark_stuck(&share);
        assert!(reads.metadata(&file, None, "transfer", stop).is_ok());
        assert!(!is_stuck(&share, STUCK_TTL), "the answer cleared the mark");
    }
}

#[test]
fn a_look_whose_job_was_cancelled_is_never_taken() {
    let dir = TestDir::new("cancelled-look");
    let share = dir.dir("share");
    let file = dir.file("share/a", "a");
    let mut body = String::new();
    shares(&mut body, &share, "0:4508");
    let mut reads = SourceReads::new(Arc::new(MountTable::parse(&body)));
    let mount = reads.named(share.clone());
    let (release, held) = channel::<()>();
    assert!(reads.hand_over(&mount, Box::new(move || { let _ = held.recv(); })));
    let shown = Selected::inspect(file.to_str().unwrap()).unwrap();
    let (_hold, hits, _started, _release) = HoldGuard::install(file.clone(), Some(share));
    // Cancel arrives once the look waits behind the held one.
    let asked = std::cell::Cell::new(false);
    let cancelled = || asked.replace(true);
    let error = reads.metadata(&file, Some(&shown), "transfer", Some(&cancelled)).unwrap_err();
    assert_eq!(error, crate::backend::collide::CANCELLED);
    let (tx, rx) = channel();
    assert!(reads.hand_over(&mount, Box::new(move || tx.send(()).unwrap())));
    drop(release);
    assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok(), "the reader passes the cancelled look");
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_batch_reuses_its_reader_and_a_panic_does_not_end_it() {
    let dir = TestDir::new("reader-reuse");
    let share = dir.dir("share");
    let mut body = String::new();
    shares(&mut body, &share, "0:4503");
    let mut reads = SourceReads::new(Arc::new(MountTable::parse(&body)));
    let mount = reads.named(share.clone());
    let (tx, rx) = channel();
    let first = tx.clone();
    assert!(reads.hand_over(&mount, Box::new(move || first.send(std::thread::current().id()).unwrap())));
    assert!(reads.hand_over(&mount, Box::new(|| panic!("a look that panics"))));
    assert!(reads.hand_over(&mount, Box::new(move || tx.send(std::thread::current().id()).unwrap())));
    assert_eq!(rx.recv().unwrap(), rx.recv().unwrap());
    drop(reads);
    assert!(gone(&share));
}

#[test]
fn size_passes_are_counted_per_mount_and_local_ones_are_not() {
    let dir = TestDir::new("size-passes");
    let (share, other) = (dir.dir("share"), dir.dir("other"));
    let mut body = String::new();
    shares(&mut body, &share, "0:4504");
    shares(&mut body, &other, "0:4505");
    let table = Arc::new(MountTable::parse(&body));
    let under = |folder: &Path| vec![folder.join("a").to_str().unwrap().to_string()];
    let mut passes: Vec<_> = (0..SIZE_PASSES)
        .map(|_| SourceReads::new(Arc::clone(&table)).size_pass(&under(&share)).expect("a free place"))
        .collect();
    let mut reads = SourceReads::new(Arc::clone(&table));
    assert!(reads.size_pass(&under(&share)).is_none());
    assert!(reads.size_pass(&under(&other)).is_some());
    assert!(reads.size_pass(&under(dir.path())).is_some_and(|pass| pass.0.is_empty()));
    passes.pop();
    assert!(reads.size_pass(&under(&share)).is_some());
    drop(passes);
    assert!(gone(&share) && gone(&other));
}

#[test]
fn a_share_mounted_again_does_not_wait_for_the_one_that_hangs() {
    let dir = TestDir::new("mounted-again");
    let share = dir.dir("share");
    let file = dir.file("share/a", "a");
    let (release, held) = channel::<()>();
    let table = |device: &str| {
        let mut body = String::new();
        shares(&mut body, &share, device);
        Arc::new(MountTable::parse(&body))
    };
    let mut old = SourceReads::new(table("0:4506"));
    let mount = old.named(share.clone());
    let waited = Arc::new(AtomicUsize::new(0));
    let done = Arc::clone(&waited);
    assert!(old.hand_over(&mount, Box::new(move || {
        let _ = held.recv();
        done.store(1, Ordering::SeqCst);
    })));
    assert!(SourceReads::new(table("0:4507")).metadata(&file, None, "transfer", None).is_ok());
    assert_eq!(waited.load(Ordering::SeqCst), 0);
    drop(old);
    drop(release);
    assert!(gone(&share));
}
