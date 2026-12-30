use super::bound::{live_workers, ReadFn, REMOTE_READERS};
use super::*;
use crate::backend::searchreq::searched_status_line;
use crate::backend::searchsession::Session;
use crate::backend::testdir::TestDir;
use std::sync::{mpsc, Barrier};
use std::time::Duration;

static WORKER_SLOT_TEST_LOCK: Mutex<()> = Mutex::new(());

fn remote_body(mount: &Path) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs host:/share rw\n",
        mount.display()
    )
}

fn names_list(count: usize) -> Vec<Vec<u8>> {
    (0..count).map(|i| format!("f{i:03}.txt").into_bytes()).collect()
}

fn wait_workers_drain(target: usize) {
    let wait = std::time::Instant::now();
    while live_workers() > target && wait.elapsed() < Duration::from_secs(2) {
        std::thread::yield_now();
    }
}

#[test]
fn enotsup_remote_mount_is_read_once_and_answers_complete() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagenotsup");
    let bound = Bound::new(d.path(), &remote_body(d.path()));
    let rels = names_list(200);
    let stop = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let reader: ReadFn = Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err(crate::backend::tags::ENOTSUP)
    });
    let first = bound.read_with(&rels, &stop, Arc::clone(&reader), Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "one ENOTSUP answer skips the rest of the mount");
    assert!(first.iter().all(|slot| slot.as_deref() == Some(&[][..])), "unsupported rows settle empty, not unread");
    let second = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "a second batch on the same mount asks zero times");
    assert!(second.iter().all(|slot| slot.as_deref() == Some(&[][..])));
    // Real kernel ENOTSUP check on procfs.
    assert_eq!(crate::backend::tags::read_names(Path::new("/proc")), Err(crate::backend::tags::ENOTSUP));
}

#[test]
fn enotsup_after_a_symlink_still_short_circuits_the_mount() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagenotsupsym");
    let bound = Bound::new(d.path(), &remote_body(d.path()));
    let rels = names_list(TAG_CHUNK * 3);
    let stop = Arc::new(AtomicBool::new(false));
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let first_name = d.join("f000.txt");
    let reader: ReadFn = Arc::new(move |path| {
        counter.fetch_add(1, Ordering::SeqCst);
        if path == first_name {
            Ok(Vec::new())
        } else {
            Err(crate::backend::tags::ENOTSUP)
        }
    });
    let have = bound.read_with(&rels, &stop, Arc::clone(&reader), Duration::from_secs(2));
    let before = calls.load(Ordering::SeqCst);
    assert!(before <= REMOTE_READERS + 2, "ENOTSUP stops the mount without reading all {} rows (read {before})", rels.len());
    assert!(have.iter().all(|slot| slot.as_deref() == Some(&[][..])));
    let again = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert_eq!(calls.load(Ordering::SeqCst), before, "later chunks on the unsupported mount make zero calls");
    assert!(again.iter().all(|slot| slot.as_deref() == Some(&[][..])));
}

#[test]
fn enotsup_mount_never_hides_tags_on_a_nested_bind_mount() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagnestedbind");
    d.dir("bind");
    let tagged = d.file("bind/kept.txt", "");
    crate::backend::tags::write_names(&tagged, &["Red".to_string()]).expect("tagged");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs host:/share rw\n31 30 8:1 /src {} rw - ext4 /dev/a rw\n",
        d.path().display(),
        d.join("bind").display()
    );
    let bound = Bound::new(d.path(), &body);
    let rels: Vec<Vec<u8>> = ["r0.txt", "r1.txt", "r2.txt", "bind", "bind/kept.txt"]
        .into_iter().map(|s| s.as_bytes().to_vec()).collect();
    let stop = Arc::new(AtomicBool::new(false));
    let remote_calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&remote_calls);
    let bind_root = d.join("bind");
    let reader: ReadFn = Arc::new(move |path| {
        if path.starts_with(&bind_root) { crate::backend::tags::read_names(path) } else { counter.fetch_add(1, Ordering::SeqCst); Err(crate::backend::tags::ENOTSUP) }
    });
    let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert_eq!(remote_calls.load(Ordering::SeqCst), 1, "the ENOTSUP outer mount is asked once");
    assert!(have[0..4].iter().all(|s| s.as_deref() == Some(&[][..])));
    assert_eq!(have[4].as_deref(), Some(&["Red".to_string()][..]), "nested bind mount keeps real tags");
}

#[test]
fn steady_slow_remote_mount_past_silence_limit_succeeds_and_silence_cuts_once() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagsilence");
    let bound = Bound::new(d.path(), &remote_body(d.path()));
    let rels = names_list(6);
    let stop = Arc::new(AtomicBool::new(false));
    let silence = Duration::from_millis(90);
    let healthy: ReadFn = Arc::new(|_| Ok(vec!["Red".to_string()]));
    let (have, elapsed) = super::bound::silence::test_with_delays(
        &[Duration::from_millis(25); 6],
        || bound.read_with(&rels, &stop, healthy, silence),
    );
    // The first row is a probe. The five remaining answers alone exceed the silence limit.
    assert_eq!(elapsed, Duration::from_millis(150));
    assert!(
        have.iter().all(|slot| slot.as_deref() == Some(&["Red".to_string()][..])),
        "a healthy slow server whose answers keep arriving past the silence limit must not fail"
    );

    let d2 = TestDir::new("tagsilencecut");
    let bound2 = Bound::new(d2.path(), &remote_body(d2.path()));
    let (tx_release, rx_release) = mpsc::channel::<()>();
    let release = Arc::new(Mutex::new(rx_release));
    let first_path = d2.join("f000.txt");
    let dying: ReadFn = Arc::new(move |path| {
        if path == first_path {
            Ok(vec!["Red".to_string()])
        } else {
            let _ = release.lock().unwrap_or_else(|p| p.into_inner()).recv();
            Ok(Vec::new())
        }
    });
    let (cut, elapsed) = super::bound::silence::test_with_delays(&[Duration::from_millis(25)], || {
        bound2.read_with(&rels, &stop, dying, Duration::from_millis(80))
    });
    assert_eq!(elapsed, Duration::from_millis(105));
    assert_eq!(cut[0].as_deref(), Some(&["Red".to_string()][..]), "the answered row before the cut is kept");
    assert!(cut[1..].iter().all(Option::is_none), "rows after silence remain unread");
    assert!(crate::backend::iomount::is_stuck(d2.path(), crate::backend::iomount::STUCK_TTL), "silence marks the mount stuck");
    let retries = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&retries);
    let retry: ReadFn = Arc::new(move |_| {
        calls.fetch_add(1, Ordering::Relaxed);
        Ok(Vec::new())
    });
    let refused = bound2.read_with(&rels, &stop, retry, Duration::from_millis(80));
    assert!(refused.iter().all(Option::is_none));
    assert_eq!(retries.load(Ordering::Relaxed), 0, "a stuck mount is not read again");
    drop(tx_release);
    crate::backend::iomount::clear_stuck(d2.path());
    wait_workers_drain(0);
}

#[test]
fn dead_mount_retries_park_one_thread_so_healthy_mount_still_reads() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagparked");
    let dead_dir = d.dir("dead");
    let ok_dir = d.dir("healthy");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.sshfs host:/dead rw\n31 1 0:46 / {} rw - fuse.sshfs host:/ok rw\n",
        dead_dir.display(),
        ok_dir.display()
    );
    let bound = Bound::new(d.path(), &body);
    let dead_rels: Vec<Vec<u8>> = (0..16).map(|i| format!("dead/f{i:02}.txt").into_bytes()).collect();
    let ok_rels: Vec<Vec<u8>> = (0..12).map(|i| format!("healthy/f{i:02}.txt").into_bytes()).collect();
    let stop = Arc::new(AtomicBool::new(false));
    let (tx_release, rx_release) = mpsc::channel::<()>();
    let release = Arc::new(Mutex::new(rx_release));
    let first_dead = dead_dir.join("f00.txt");
    let first_seen = Arc::new(AtomicBool::new(false));
    let (dead_c, ok_c, seen_c) = (dead_dir.clone(), ok_dir.clone(), Arc::clone(&first_seen));
    let reader: ReadFn = Arc::new(move |path| {
        if path.starts_with(&ok_c) {
            return Ok(vec!["Red".to_string()]);
        }
        if path == first_dead && !seen_c.swap(true, Ordering::SeqCst) {
            return Ok(vec!["Blue".to_string()]);
        }
        assert!(path.starts_with(&dead_c));
        let _ = release.lock().unwrap_or_else(|p| p.into_inner()).recv();
        Ok(Vec::new())
    });

    // Round 1: mount answers entry 0 (marks probed), then dies mid-group -> parks up to REMOTE_READERS and clears probed.
    let base_workers = live_workers();
    let r1 = bound.read_with(&dead_rels, &stop, Arc::clone(&reader), Duration::from_millis(80));
    assert_eq!(r1[0].as_deref(), Some(&["Blue".to_string()][..]));
    assert!(r1[1..].iter().all(Option::is_none));
    let after_r1 = live_workers();
    assert!(after_r1 <= base_workers + REMOTE_READERS, "first death parks at most {REMOTE_READERS} workers");

    // Round 2 (after STUCK_TTL): mount must re-probe with 1 thread, not spawn 8 more and exhaust MAX_LIVE_WORKERS.
    crate::backend::iomount::clear_stuck(&dead_dir);
    let r2 = bound.read_with(&dead_rels, &stop, Arc::clone(&reader), Duration::from_millis(80));
    assert!(r2.iter().all(Option::is_none));
    let after_r2 = live_workers();
    assert!(
        after_r2 <= after_r1 + 1,
        "retry on a dead mount must park at most 1 probe thread (was {after_r1}, now {after_r2})"
    );

    // Round 3: a second retry also parks at most 1 thread.
    crate::backend::iomount::clear_stuck(&dead_dir);
    let _ = bound.read_with(&dead_rels, &stop, Arc::clone(&reader), Duration::from_millis(80));
    let after_r3 = live_workers();
    assert!(after_r3 <= after_r2 + 1, "second retry parks at most 1 probe thread (was {after_r2}, now {after_r3})");

    // Healthy mount still has free worker slots and reads every tag cleanly.
    let healthy = bound.read_with(&ok_rels, &stop, reader, Duration::from_secs(2));
    assert!(
        healthy.iter().all(|slot| slot.as_deref() == Some(&["Red".to_string()][..])),
        "healthy mount must still read all tags after retries on a dead mount"
    );

    drop(tx_release);
    crate::backend::iomount::clear_stuck(&dead_dir);
    wait_workers_drain(base_workers);
}

#[test]
fn remote_mount_with_tags_reads_concurrently_within_reader_bound() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagconcurrent");
    let bound = Bound::new(d.path(), &remote_body(d.path()));
    let rels = names_list(20);
    let stop = Arc::new(AtomicBool::new(false));
    let first_path = d.join("f000.txt");
    let pair = Arc::new(Barrier::new(2));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(AtomicUsize::new(0));
    let (pair_c, in_c, peak_c, arr_c) = (Arc::clone(&pair), Arc::clone(&in_flight), Arc::clone(&peak), Arc::clone(&arrived));
    let reader: ReadFn = Arc::new(move |path| {
        let now = in_c.fetch_add(1, Ordering::SeqCst) + 1;
        peak_c.fetch_max(now, Ordering::SeqCst);
        if path != first_path && arr_c.fetch_add(1, Ordering::SeqCst) < 2 {
            pair_c.wait();
        }
        in_c.fetch_sub(1, Ordering::SeqCst);
        Ok(vec!["Red".to_string()])
    });
    let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(2));
    assert!(have.iter().all(|slot| slot.as_deref() == Some(&["Red".to_string()][..])));
    let seen = peak.load(Ordering::SeqCst);
    assert!((2..=REMOTE_READERS).contains(&seen), "expected 2..={REMOTE_READERS} concurrent readers, saw {seen}");
}

#[test]
fn cut_remote_mount_surfaces_partial_unreadable_and_clears_on_recovery() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagpartialwire");
    let tagged = d.file("holiday.jpg", "");
    d.file("notes.txt", "");
    crate::backend::tags::write_names(&tagged, &["Red".to_string()]).expect("tagged");
    let (tx, rx) = crate::backend::events::channel();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_async(&root, &root, false, tx);
    s.join_walk();
    crate::backend::searchwalkhold::take_joined_walk(&rx, Duration::from_secs(10));
    s.body = remote_body(d.path());
    crate::backend::iomount::mark_stuck(d.path());

    let _ = s.query(1, "tag:Red", 50).expect("answers");
    let mut settled = None;
    while rx.recv_timeout(Duration::from_millis(300)).is_ok() {
        if s.poll_walked() {
            settled = s.re_answer_standing().or(settled);
        }
    }
    let settled = settled.expect("settled answer");
    assert!(!settled.walking);
    assert_eq!(settled.partial, Some("unreadable"), "cut tag read must report partial unreadable");
    let wire = searched_status_line(settled.total, settled.indexed, settled.ms, settled.r#gen, settled.walking, settled.partial);
    assert!(wire.contains(r#""partial":true,"partial_reason":"unreadable""#), "wire line: {wire}");

    let plain = s.query(2, "holiday", 50).expect("plain query");
    assert_eq!(plain.partial, None, "plain filename query on complete index stays complete");

    crate::backend::iomount::clear_stuck(d.path());
    let _ = s.query(3, "tag:Red", 50).expect("retry query");
    let mut recovered = None;
    while rx.recv_timeout(Duration::from_millis(300)).is_ok() {
        if s.poll_walked() {
            recovered = s.re_answer_standing().or(recovered);
        }
    }
    let recovered = recovered.expect("recovered answer");
    assert!(!recovered.walking);
    assert_eq!(recovered.partial, None, "recovered tag read clears partial");
    assert_eq!(recovered.total, 1);
}

#[test]
fn cancel_mid_remote_read_stops_promptly_without_marking_mount_stuck() {
    let _slot_guard = WORKER_SLOT_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let d = TestDir::new("tagcancelprompt");
    let bound = Bound::new(d.path(), &remote_body(d.path()));
    let rels = names_list(4);
    let stop = Arc::new(AtomicBool::new(false));
    let (tx_entered, rx_entered) = mpsc::channel::<()>();
    let (tx_release, rx_release) = mpsc::channel::<()>();
    let release = Arc::new(Mutex::new(rx_release));
    let entered = Arc::new(Mutex::new(Some(tx_entered)));
    let reader: ReadFn = Arc::new(move |_| {
        if let Some(tx) = entered.lock().unwrap_or_else(|p| p.into_inner()).take() {
            let _ = tx.send(());
        }
        let _ = release.lock().unwrap_or_else(|p| p.into_inner()).recv();
        Ok(Vec::new())
    });
    let stop_c = Arc::clone(&stop);
    let t0 = std::time::Instant::now();
    let stopper = std::thread::spawn(move || {
        rx_entered.recv_timeout(Duration::from_secs(2)).expect("worker entered");
        stop_c.store(true, Ordering::Relaxed);
    });
    let have = bound.read_with(&rels, &stop, reader, Duration::from_secs(5));
    stopper.join().unwrap();
    let elapsed = t0.elapsed();
    assert!(elapsed < Duration::from_secs(1), "cancel must not wait for 5s deadline (took {elapsed:?})");
    assert!(have.iter().all(Option::is_none));
    assert!(!crate::backend::iomount::is_stuck(d.path(), crate::backend::iomount::STUCK_TTL), "cancel must not mark mount stuck");
    drop(tx_release);
    wait_workers_drain(0);
}

#[path = "searchtags_errors_tests.rs"]
mod error_tests;
