use super::*;
use crate::backend::collide::Policy;
use crate::backend::iomount::{is_stuck, mark_stuck, test_hold_body, STUCK_TTL};
use crate::backend::menu_actions::remote::test_seams::HoldGuard;
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use std::sync::mpsc::channel;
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
fn a_dozen_cancelled_copies_hold_at_most_two_readers_and_write_nothing_later() {
    let dir = TestDir::new("silent-source");
    let (share, dest) = (dir.dir("share"), dir.dir("dest"));
    let a = dir.file("share/a", "a");
    let b = dir.file("share/b", "b");
    let local = dir.file("local.txt", "local");
    let mut body = "1 0 0:0 / / rw - ext4 /dev/a rw\n".to_string();
    shares(&mut body, &share, "0:4501");
    let _body = test_hold_body(body);
    let a_shown = Selected::inspect(a.to_str().unwrap()).unwrap();
    let b_shown = Selected::inspect(b.to_str().unwrap()).unwrap();
    let (hold_a, hits_a, _, _release_a) = HoldGuard::install(a.clone(), Some(share.clone()));
    let (hold_b, hits_b, _, _release_b) = HoldGuard::install(b.clone(), None);
    for id in 1..=12 {
        let cancel = Arc::new(AtomicBool::new(false));
        let (trigger, at) = (Arc::clone(&cancel), share.clone());
        let (file, item) = if id == 2 { (&b, &b_shown) } else { (&a, &a_shown) };
        let hits = Arc::clone(if id == 2 { &hits_b } else { &hits_a });
        let press = std::thread::spawn(move || {
            let asked = soon(|| {
                if id <= 2 {
                    hits.load(Ordering::SeqCst) == 1
                } else {
                    servers().iter().any(|(mount, server)| mount.0 == at && server.pending.len() == 1)
                }
            });
            trigger.store(true, Ordering::SeqCst);
            assert!(asked, "look {id} never reached the reader");
        });
        assert_eq!(copy(id, file, item.clone(), &dest, &cancel), (0, 0, true), "copy {id}");
        press.join().unwrap();
    }
    let all = servers();
    let server = all.iter().find(|(mount, _)| mount.0 == share).unwrap().1;
    assert_eq!((server.readers, server.in_flight, server.pending.len()), (2, 2, 0));
    drop(all);
    let near = Selected::inspect(local.to_str().unwrap()).unwrap();
    assert_eq!(copy(13, &local, near, &dest, &Arc::default()), (1, 0, false));
    drop((hold_a, hold_b));
    assert!(gone(&share), "the readers leave once the looks return");
    assert_eq!(hits_a.load(Ordering::SeqCst), 1);
    assert_eq!(hits_b.load(Ordering::SeqCst), 1);
    assert!(!dest.join("a").exists() && !dest.join("b").exists());
    assert_eq!(copy(14, &a, a_shown, &dest, &Arc::default()), (1, 0, false));
    assert_eq!(std::fs::read_to_string(dest.join("a")).unwrap(), "a");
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
    let holds = hold_readers(&mut reads, &mount);
    let shown = Selected::inspect(file.to_str().unwrap()).unwrap();
    let (_hold, hits, _started, _release) = HoldGuard::install(file.clone(), Some(share));
    // Cancel arrives once the look waits behind the held one.
    let asked = std::cell::Cell::new(false);
    let cancelled = || asked.replace(true);
    let error = reads.metadata(&file, Some(&shown), "transfer", Some(&cancelled)).unwrap_err();
    assert_eq!(error, crate::backend::collide::CANCELLED);
    let (tx, rx) = channel();
    assert!(reads.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(move || tx.send(()).unwrap())).is_ok());
    drop(holds);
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
    assert!(reads.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(move || first.send(std::thread::current().id()).unwrap())).is_ok());
    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let idle = || {
        let all = servers();
        all[&mount].in_flight == 0 && all[&mount].pending.is_empty()
    };
    assert!(soon(idle));
    assert!(reads.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(|| panic!("a look that panics"))).is_ok());
    assert!(soon(idle));
    assert!(reads.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(move || tx.send(std::thread::current().id()).unwrap())).is_ok());
    assert_eq!(first, rx.recv_timeout(Duration::from_secs(2)).unwrap());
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
    assert!(old.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(move || {
        let _ = held.recv();
        done.store(1, Ordering::SeqCst);
    })).is_ok());
    assert!(SourceReads::new(table("0:4507")).metadata(&file, None, "transfer", None).is_ok());
    assert_eq!(waited.load(Ordering::SeqCst), 0);
    drop(old);
    drop(release);
    assert!(gone(&share));
}

fn hold_selected_read(
    shown: Selected, table: Arc<MountTable>, cancel: Arc<AtomicBool>,
) -> std::thread::JoinHandle<Result<Metadata, String>> {
    let file = shown.path.clone();
    std::thread::spawn(move || {
        SourceReads::new(table).metadata(&file, Some(&shown), "transfer", Some(&|| cancel.load(Ordering::Acquire)))
    })
}

#[test]
fn a_live_held_read_does_not_block_a_healthy_sibling_copy() {
    let dir = TestDir::new("live-sibling");
    let (share, dest) = (dir.dir("share"), dir.dir("dest"));
    let a = dir.file("share/a", "a");
    let b = dir.file("share/b", "sibling");
    let selected_a = Selected::inspect(a.to_str().unwrap()).unwrap();
    let selected_b = Selected::inspect(b.to_str().unwrap()).unwrap();
    let mut body = String::new();
    shares(&mut body, &share, "0:4513");
    let table = Arc::new(MountTable::parse(&body));
    let (hold, _, entered, _release) = HoldGuard::install(a, Some(share.clone()));
    let cancel = Arc::new(AtomicBool::new(false));
    let first = hold_selected_read(selected_a, table, Arc::clone(&cancel));
    entered.recv_timeout(Duration::from_secs(2)).unwrap();
    let (sent, done) = channel();
    let target = dest.clone();
    let sibling = std::thread::spawn(move || {
        let _body = test_hold_body(body);
        let result = copy(1, &b, selected_b, &target, &Arc::default());
        sent.send(result).unwrap();
    });
    let result = done.recv_timeout(Duration::from_secs(2));
    let a_still_live = !first.is_finished() && !cancel.load(Ordering::Acquire);
    let mount = (share.clone(), "0:4513".to_string());
    let readers = servers()[&mount].readers;
    drop(hold);
    assert!(first.join().unwrap().is_ok());
    sibling.join().unwrap();
    assert_eq!(result, Ok((1, 0, false)), "the sibling must finish before releasing A");
    assert!(a_still_live);
    assert_eq!(readers, MAX_READERS);
    assert_eq!(std::fs::read_to_string(dest.join("b")).unwrap(), "sibling");
    assert!(gone(&share));
}

#[test]
fn a_cancelled_held_read_does_not_block_a_healthy_sibling() {
    let dir = TestDir::new("healthy-sibling");
    let share = dir.dir("share");
    let a = dir.file("share/a", "a");
    let b = dir.file("share/b", "sibling");
    let selected_a = Selected::inspect(a.to_str().unwrap()).unwrap();
    let selected = Selected::inspect(b.to_str().unwrap()).unwrap();
    let mut body = String::new();
    shares(&mut body, &share, "0:4509");
    let table = Arc::new(MountTable::parse(&body));
    let (_hold, _, entered, _release) = HoldGuard::install(a.clone(), Some(share.clone()));
    let cancel = Arc::new(AtomicBool::new(false));
    let first = hold_selected_read(selected_a, Arc::clone(&table), Arc::clone(&cancel));
    entered.recv_timeout(Duration::from_secs(2)).unwrap();
    cancel.store(true, Ordering::Release);
    assert_eq!(first.join().unwrap().unwrap_err(), crate::backend::collide::CANCELLED);
    let result = SourceReads::new(table).metadata(&b, Some(&selected), "trash", None);
    assert_eq!(result.unwrap().len(), 7);
    assert!(!is_stuck(&share, STUCK_TTL));
}

fn hold_readers(reads: &mut SourceReads, mount: &Mount) -> Vec<std::sync::mpsc::Sender<()>> {
    (0..MAX_READERS).map(|_| {
        let (release, held) = channel::<()>();
        let (started, running) = channel();
        let call = Arc::new(Delivery::queued());
        assert!(reads.hand_over(mount, Arc::clone(&call), Box::new(move || {
            assert!(call.begin());
            started.send(()).unwrap();
            let _ = held.recv();
        })).is_ok());
        running.recv_timeout(Duration::from_secs(2)).unwrap();
        release
    }).collect()
}

#[test]
fn a_thousand_cancelled_waiters_leave_only_the_held_reads() {
    let dir = TestDir::new("cancelled-waiters");
    let share = dir.dir("share");
    let b = dir.file("share/b", "b");
    let selected = Selected::inspect(b.to_str().unwrap()).unwrap();
    let mut body = String::new();
    shares(&mut body, &share, "0:4510");
    let table = Arc::new(MountTable::parse(&body));
    let mut reads = SourceReads::new(table);
    let mount = reads.named(share.clone());
    let holds = hold_readers(&mut reads, &mount);
    for _ in 0..1000 {
        let asked = std::cell::Cell::new(false);
        let stop = || asked.replace(true);
        assert_eq!(reads.metadata(&b, Some(&selected), "transfer", Some(&stop)).unwrap_err(), crate::backend::collide::CANCELLED);
    }
    let all = servers();
    let server = &all[&mount];
    assert_eq!((server.pending.len(), server.in_flight), (0, MAX_READERS));
    drop(all);
    drop((holds, reads));
    assert!(gone(&share));
}

#[test]
fn a_queued_trash_lookup_times_out_without_marking_the_mount() {
    let dir = TestDir::new("queued-trash");
    let share = dir.dir("share");
    let b = dir.file("share/b", "b");
    let selected = Selected::inspect(b.to_str().unwrap()).unwrap();
    let mut body = String::new();
    shares(&mut body, &share, "0:4511");
    let mut reads = SourceReads::new(Arc::new(MountTable::parse(&body)));
    let mount = reads.named(share.clone());
    let holds = hold_readers(&mut reads, &mount);
    let (_sibling, hits, _, _release_b) = HoldGuard::install(b.clone(), None);
    let result = reads.metadata(&b, Some(&selected), "trash", None);
    assert_eq!(result.unwrap_err(), "Other file checks are still waiting. Try again.");
    assert_eq!(hits.load(Ordering::Acquire), 0);
    assert!(!is_stuck(&share, STUCK_TTL));
    drop((holds, reads));
    assert!(gone(&share));
}

#[test]
fn a_full_source_queue_refuses_an_extra_check_and_a_dropped_ticket_frees_a_slot() {
    let dir = TestDir::new("bounded-source-queue");
    let share = dir.dir("share");
    let file = dir.file("share/a", "a");
    let mut body = String::new();
    shares(&mut body, &share, "0:4512");
    let mut reads = SourceReads::new(Arc::new(MountTable::parse(&body)));
    let mount = reads.named(share.clone());
    let holds = hold_readers(&mut reads, &mount);

    let mut tickets = Vec::new();
    for _ in 0..MAX_PENDING {
        let call = Arc::new(Delivery::queued());
        assert!(reads.hand_over(&mount, Arc::clone(&call), Box::new(|| {})).is_ok());
        tickets.push(ReadTicket { mount: &mount, call });
    }
    let error = reads.metadata(&file, None, "trash", None).unwrap_err();
    assert_eq!(error, "Other file checks are still waiting. Try again.");
    assert!(!is_stuck(&share, STUCK_TTL));
    assert_eq!(servers()[&mount].pending.len(), MAX_PENDING);

    drop(tickets.pop());
    assert_eq!(servers()[&mount].pending.len(), MAX_PENDING - 1);
    assert!(reads.hand_over(&mount, Arc::new(Delivery::queued()), Box::new(|| {})).is_ok());
    drop(tickets);
    drop((holds, reads));
    assert!(gone(&share));
}
