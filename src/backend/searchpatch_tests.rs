use crate::backend::searchsession::Session;
use crate::backend::searchwalk::WalkProbes;
use crate::backend::searchwalkhold::{is_delta, wait_walk_landed};
use crate::backend::testdir::TestDir;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn scope_of(d: &TestDir) -> String {
    d.path().to_str().expect("utf-8").to_string()
}

#[test]
fn a_query_asked_while_a_cancelled_walk_winds_down_does_not_claim_a_landing() {
    let d = TestDir::new("cancelwinding");
    for i in 0..4 {
        d.dir(&format!("d{}", i));
        d.file(&format!("bench-{}.txt", i), "");
    }
    let scope = scope_of(&d);
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_at(2);
    let mut s = Session::open_async_with_probes(&scope, &scope, false, walked_tx, Arc::clone(&probes));
    parked.recv_timeout(Duration::from_secs(30)).expect("the walk parks on its second directory");
    s.cancel_walk().expect("a running walk cancels");
    // The walk thread is still parked, as a remote read past its cancel would leave it.
    let answer = s.query(1, "bench", 100).expect("generation 1 answers");
    assert!(!answer.walking, "a cancelled walk never lands a re-run, so no answer may say it still runs");
    release.send(()).expect("the parked walk takes its release");
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), is_delta);
    assert!(!s.poll_walked(), "the landing of a cancelled walk is swallowed");
    assert!(s.landing().is_none(), "nothing is left to re-run, so the client would wait for ever");
}

#[test]
fn an_own_write_into_a_directory_the_walk_has_not_read_adds_its_rows_once() {
    let d = TestDir::new("walkpatch");
    d.dir("sub");
    d.file("sub/a.txt", "");
    let scope = scope_of(&d);
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_in("sub");
    let mut s = Session::open_async_with_probes(&scope, &scope, false, walked_tx, Arc::clone(&probes));
    parked.recv_timeout(Duration::from_secs(30)).expect("the walk parks as it opens sub");
    let added = d.file("sub/new.txt", "");
    s.patch_after_write(&added);
    release.send(()).expect("the parked walk takes its release");
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), is_delta);
    assert!(s.poll_walked(), "the landing announces once");
    let answer = s.query(1, "txt", 100).expect("generation 1 answers");
    assert_eq!(answer.total, 2, "the walk and the patch both read sub, and each file is one row");
    assert_eq!(s.indexed(), 3, "sub, sub/a.txt and sub/new.txt");
}

#[test]
fn a_paste_of_many_items_into_one_folder_patches_that_folder_once() {
    let d = TestDir::new("patchbatch");
    d.dir("sub");
    let landed: Vec<PathBuf> = (0..20).map(|i| d.file(&format!("sub/f{:02}.txt", i), "")).collect();
    let scope = scope_of(&d);
    let mut s = Session::open_sync(&scope, &scope, false);
    let before = s.index.lock().unwrap().scanned.load(Ordering::Relaxed);
    assert!(!s.patch_after_writes(&landed), "already indexed items owe no second answer");
    let scanned = s.index.lock().unwrap().scanned.load(Ordering::Relaxed) - before;
    assert_eq!(scanned, 20, "twenty landed items inspect only their directory block");
    let added = d.file("sub/new.txt", "");
    assert!(s.patch_after_writes(&[added]), "an added row owes a search answer");
}

#[test]
fn a_session_asks_the_bound_for_its_roots_figures_on_the_walker_thread() {
    crate::backend::iomount::test_reset();
    let d = TestDir::new("openbound");
    d.file("a.txt", "");
    let scope = scope_of(&d);
    let (tx, _rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let mut s = Session::open_async_with_probes(&scope, &scope, false, tx, Arc::clone(&probes));
    assert_eq!(crate::backend::iomount::test_calls(), 0, "open must not call iomount on the request loop");
    s.join_walk();
    assert_eq!(
        probes.root_bound_calls.load(Ordering::Relaxed),
        1,
        "the walker thread must ask the bound for the root figures"
    );
    assert!(s.dev != 0 && s.writable, "a live root still answers its own figures");
}

#[test]
fn opening_a_remote_search_makes_no_mount_call_on_the_request_loop_and_holds_safe_defaults() {
    use std::os::unix::fs::PermissionsExt;
    crate::backend::iomount::test_reset();
    let d = TestDir::new("openremoteloop");
    d.file("a.txt", "");
    let scope = scope_of(&d);
    let (tx, _rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    *probes.body.lock().unwrap() = Some(format!(
        "20 1 0:99 / {scope} rw - nfs4 127.0.0.1:/export rw\n"
    ));
    let (parked_tx, parked_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    *probes.root_hold.lock().unwrap() = Some((parked_tx, release_rx));
    let mut s = Session::open_async_with_probes(&scope, &scope, false, tx, Arc::clone(&probes));
    assert_eq!(
        crate::backend::iomount::test_calls(),
        0,
        "opening a remote search must not call iomount on the request loop"
    );
    parked_rx.recv_timeout(Duration::from_secs(30)).expect("walker parks before root probe");
    let before = s.query(1, "a", 10).expect("query while root probe waits answers safely");
    assert_eq!((before.total, before.dev, before.writable), (0, 0, false));
    release_tx.send(()).unwrap();
    s.join_walk();
    assert_eq!(probes.root_bound_calls.load(Ordering::Relaxed), 1);
    let after = s.query(2, "a", 10).expect("query after walk carries resolved figures");
    assert_eq!(after.total, 1);
    assert!(after.dev != 0 && after.writable);

    let ro = TestDir::new("openremotero");
    ro.file("secret.txt", "");
    std::fs::set_permissions(ro.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let ro_scope = scope_of(&ro);
    let (tx2, _rx2) = crate::backend::events::channel();
    let probes2 = Arc::new(WalkProbes::new());
    *probes2.body.lock().unwrap() = Some(format!(
        "21 1 0:98 / {ro_scope} rw - fuse.sshfs host:/export rw\n"
    ));
    let mut s2 = Session::open_async_with_probes(&ro_scope, &ro_scope, false, tx2, Arc::clone(&probes2));
    assert_eq!(crate::backend::iomount::test_calls(), 0);
    s2.join_walk();
    let ans_ro = s2.query(1, "secret", 10).expect("read-only scope answers");
    let _ = std::fs::set_permissions(ro.path(), std::fs::Permissions::from_mode(0o755));
    assert_eq!(ans_ro.total, 1);
    assert!(ans_ro.dev != 0 && !ans_ro.writable, "read-only root must report writable=false");
}

// A walk parked in sub, with done already indexed and its old.txt renamed to new.txt on disk and in the patch queue.
fn renamed_behind_a_parked_walk(
    tag: &str,
) -> (TestDir, Session, std::sync::mpsc::Receiver<crate::backend::events::Event>, std::sync::mpsc::Sender<()>) {
    let d = TestDir::new(tag);
    d.dir("done");
    d.dir("sub");
    let old = d.file("done/old.txt", "");
    d.file("sub/x.txt", "");
    let scope = scope_of(&d);
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_in("sub");
    let mut s = Session::open_async_with_probes(&scope, &scope, false, walked_tx, Arc::clone(&probes));
    parked.recv_timeout(Duration::from_secs(30)).expect("the walk parks as it opens sub");
    for _ in 0..1000 {
        if s.indexed() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(s.indexed(), 3, "done, sub and done/old.txt are indexed before the rename");
    let new = d.join("done/new.txt");
    std::fs::rename(&old, &new).expect("the sandbox renames");
    assert!(!s.patch_after_write(&new), "a patch behind a running walk waits");
    (d, s, walked_rx, release)
}

#[test]
fn a_patch_that_waited_for_the_walk_applies_at_its_landing() {
    let (_d, mut s, walked_rx, release) = renamed_behind_a_parked_walk("patchlanding");
    release.send(()).expect("the parked walk takes its release");
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), is_delta);
    assert!(s.poll_walked(), "the landing announces once");
    assert_eq!(s.query(1, "new", 100).expect("generation 1 answers").total, 1, "the renamed file is indexed");
    assert_eq!(s.query(2, "old", 100).expect("generation 2 answers").total, 0, "the old name is gone");
}

#[test]
fn a_patch_that_waited_for_the_walk_applies_when_the_walk_is_cancelled() {
    let (_d, mut s, _walked_rx, release) = renamed_behind_a_parked_walk("patchcancel");
    s.cancel_walk().expect("a running walk cancels");
    assert_eq!(s.query(1, "new", 100).expect("generation 1 answers").total, 1, "the renamed file is indexed");
    assert_eq!(s.query(2, "old", 100).expect("generation 2 answers").total, 0, "the old name is gone");
    drop(release);
}

#[test]
fn a_walker_that_has_read_a_directory_pushes_nothing_once_the_walk_is_cancelled() {
    let d = TestDir::new("cancellate");
    d.dir("sub");
    d.file("sub/x.txt", "");
    let scope = scope_of(&d);
    let (walked_tx, walked_rx) = crate::backend::events::channel();
    let probes = Arc::new(WalkProbes::new());
    let (parked, release) = probes.test_hold_walk_late_in("sub");
    let mut s = Session::open_async_with_probes(&scope, &scope, false, walked_tx, Arc::clone(&probes));
    parked.recv_timeout(Duration::from_secs(30)).expect("the walk parks with sub read and not yet pushed");
    let added = d.file("sub/new.txt", "");
    s.patch_after_write(&added);
    s.cancel_walk().expect("a running walk cancels");
    release.send(()).expect("the parked walk takes its release");
    wait_walk_landed(&walked_rx, &s, Duration::from_secs(30), is_delta);
    let answer = s.query(1, "txt", 100).expect("generation 1 answers");
    assert_eq!(answer.total, 2, "the patch read sub once and the cancelled walk added nothing to it");
    assert_eq!(s.indexed(), 3, "sub, sub/x.txt and sub/new.txt");
}

#[test]
fn a_change_the_landing_applies_re_runs_an_answer_given_after_the_walk() {
    for held in [false, true] {
        let d = TestDir::new("landingdelta");
        d.dir("deep/child");
        let scope = scope_of(&d);
        let (tx, rx) = crate::backend::events::channel();
        let probes = Arc::new(WalkProbes::new());
        let (parked, release) = probes.test_hold_walk_in("child");
        let mut s = Session::open_async_with_probes(&scope, &scope, false, tx.clone(), probes);
        parked.recv_timeout(Duration::from_secs(30)).expect("the walk parks before reading child");
        if held { assert!(s.ask(41, "needle", 3, &tx).is_none()); }
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
                Ok(crate::backend::events::Event::SearchWalked) => break,
                Ok(crate::backend::events::Event::SearchHeld | crate::backend::events::Event::SearchDelta(_)) => {},
                _ => panic!("the walk did not land"),
            }
        }
        // A hold timer can answer after the walk finishes but before the loop processes its landing.
        let answered = if held { s.answer_held() } else { s.ask(41, "needle", 3, &tx) }.unwrap();
        assert_eq!((answered.r#gen, answered.total, answered.walking), (41, 0, false));
        assert!(s.landing().is_none(), "the completed answer does not itself need a re-run");
        d.file("deep/child/needle-a", "a");
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
                Ok(crate::backend::events::Event::SearchDelta(token)) => {
                    assert_eq!(token, s.watch_token(), "the pending change belongs to this session");
                    break;
                }
                Ok(crate::backend::events::Event::SearchHeld) => {},
                _ => panic!("the external create did not publish its watch delta"),
            }
        }
        assert!(s.poll_walked(), "the landing announces once");
        assert_eq!(s.landing(), Some((41, "needle".to_string(), 3)), "the landing arms the standing re-run branch");
        assert!(s.answer_held().is_none(), "the already answered query is no longer held");
        let landed = s.re_answer_standing().expect("the landing's change re-runs the standing query");
        assert_eq!((landed.r#gen, landed.total, landed.walking), (41, 1, false));
        assert_eq!(landed.rows[0].0, "deep/child/needle-a");
        assert!(s.landing().is_none(), "one re-run");
        assert!(!s.poll_walked(), "one landing");
        assert!(!s.apply_watch_deltas(), "the landing already took the delta");
    }
}

#[test]
fn an_unwatched_own_write_checks_the_standing_answer_without_a_membership_change() {
    let d = TestDir::new("patch-unwatched-meta");
    let file = d.file("hit.txt", "old");
    let scope = scope_of(&d);
    let mut s = Session::open_sync(&scope, &scope, false);
    s.watch = None;
    assert_eq!(s.query(7, "hit", 1).unwrap().total, 1);
    std::fs::write(&file, "different size").unwrap();

    assert!(s.patch_after_writes(&[file]), "the own write owes a metadata check");
    let updated = s.answer_watch_delta(Default::default()).unwrap();
    assert_eq!((updated.r#gen, updated.total), (7, 1));
    assert!(updated.watch_delta.unwrap().touches.touched.contains(Path::new("hit.txt")));
}

#[test]
fn unwatched_own_writes_drop_detail_at_the_cap_and_force_an_answer() {
    let d = TestDir::new("patch-unwatched-cap");
    let paths: Vec<_> = (0..=4096).map(|i| d.file(&format!("hit-{i:04}.txt"), "")).collect();
    let scope = scope_of(&d);
    let mut session = Session::open_sync(&scope, &scope, false);
    session.watch = None;
    assert_eq!(session.query(7, "hit", 1).unwrap().total, paths.len());

    assert!(session.patch_after_writes(&paths[..4096]));
    assert!(session.patch_after_writes(&paths[..1]));
    let pending = session.pending_delta.as_ref().unwrap();
    assert_eq!((pending.touches.touched.len(), pending.touches.row_touches.len()), (4096, 4096));
    assert!(!pending.touches.touched_all && !pending.force_emit);

    assert!(session.patch_after_writes(&paths[4096..]));
    let answer = session.answer_watch_delta(Default::default()).unwrap();
    assert_eq!((answer.r#gen, answer.total), (7, paths.len()));
    let delta = answer.watch_delta.unwrap();
    assert!(delta.touches.touched_all && delta.force_emit);
    assert!(delta.touches.touched.is_empty() && delta.touches.row_touches.is_empty());

    assert!(session.patch_after_writes(&paths[..1]));
    let watch = crate::backend::searchdelta::StructuralDelta {
        touches: crate::backend::searchwatch::Delta { touched_all: true, ..Default::default() },
        ..Default::default()
    };
    let merged = session.answer_watch_delta(watch).unwrap().watch_delta.unwrap();
    assert!(merged.touches.touched_all && merged.force_emit, "a saturated watch batch also loses own-write detail");
}
