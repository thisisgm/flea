use super::*;
use crate::backend::testdir::TestDir;

const REPLY_DEADLINE: Duration = Duration::from_secs(30);
const THUMB_TEST_WORKERS: usize = 1;

#[test]
fn a_remote_window_error_names_window_and_the_exact_listed_path() {
    const REMOTE_PATH: &str = "/run/user/999991/gvfs/smb-share:server=test,share=wire/folder \"caf\u{e9}\"\\name/../";
    const NO_WATCH: i32 = -1;
    let tb = Tables::load();
    let (events, events_rx) = crate::backend::events::channel();
    let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
    let (results, _done) = channel();
    let cache_root = std::env::temp_dir().join("flea-window-error-cache");
    let pool = Pool::new(
        THUMB_TEST_WORKERS,
        results,
        cache_root.clone(),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let cache = Cache::at(cache_root);
    let (tx, _rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _flash_rx) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let (mut watch, mut peeks) = (
        Watch::start(events.clone()),
        PeekWatch::start(events.clone()),
    );
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = super::super::watchpoll::Poller::new(events.clone());
    let done = super::super::iomount::ListOut {
        listing: Listing::new(),
        read_ms: 0.0,
        sort_ms: 0.0,
        sized: Vec::new(),
        known: None,
        dev: 0,
        writable: true,
        first_metas: Vec::new(),
        first_start: 0,
        first_ms: 0.0,
        watch_wd: NO_WATCH,
        watch_mount: PathBuf::new(),
    };
    let mut out = Vec::new();
    adopt_listed(&mut out, &mut st, &pool, &tb, REMOTE_PATH, done, false);
    let listed = String::from_utf8(std::mem::take(&mut out)).expect("the listing wire is UTF-8");
    let header = listed.lines().next().expect("the listing has a header");
    assert_eq!(
        crate::json::field_str(header, "t").as_deref(),
        Some("listed")
    );
    let listed_path =
        crate::json::field_str(header, "path").expect("the header names its directory");
    assert_eq!(
        listed_path.as_bytes(),
        REMOTE_PATH.as_bytes(),
        "the listing preserves the input spelling"
    );
    assert!(
        super::super::iomount::is_remote(&st.base, ""),
        "the fixture takes the remote window branch"
    );
    let mount = super::super::iomount::mount_key(&st.base, "");
    super::super::iomount::mark_stuck(&mount);
    let calls_before = super::super::iomount::test_calls();
    let mut gate = Gate::new(events.clone());
    assert!(
        handle_line(
            r#"{"c":"window","start":0,"count":1}"#,
            &mut out,
            &mut st,
            RequestContext {
                tb: &tb,
                pool: &pool,
                cache: &cache,
                ops: &mut ops,
                flash: &mut flash,
                watch: &mut watch,
                peeks: &mut peeks,
                fsinfo: &mut fsinfo,
                poller: &poller,
                loop_tx: &events,
                gate: &mut gate
            }
        ) == Control::Continue
    );
    assert_eq!(
        super::super::iomount::test_calls(),
        calls_before,
        "the loop's own thread waits on no mount"
    );
    let Ok(Event::Rows(landing)) = events_rx.recv_timeout(REPLY_DEADLINE) else {
        panic!("the window's worker answers");
    };
    let Some(listwork::Rows::Window(done)) = gate.landed(*landing) else {
        panic!("the gate waits for that window");
    };
    windowreq::away::land(&mut out, &mut st, &tb, &pool, done);
    super::super::iomount::clear_stuck(&mount);
    let response = String::from_utf8(out).expect("the error wire is UTF-8");
    let mut lines = response.lines();
    let error = lines.next().expect("the refused window emits an error");
    assert_eq!(
        crate::json::field_str(error, "t").as_deref(),
        Some("error"),
        "{error}"
    );
    assert_eq!(
        crate::json::field_str(error, "where").as_deref(),
        Some("window"),
        "the window emitter identifies its operation: {error}"
    );
    let error_path = crate::json::field_str(error, "path").expect("the error names its directory");
    assert_eq!(error_path.as_bytes(), listed_path.as_bytes(), "the window error path must be byte-equal to the listed path; error={error_path:?}, listed={listed_path:?}");
    assert!(crate::json::field_str(error, "msg")
        .expect("the error carries its cause")
        .contains("not responding"));
    assert!(
        lines.next().is_none(),
        "a refused window emits no rows: {response}"
    );
}

#[test]
fn a_held_link_keeps_requests_responsive_and_holds_the_operation_slot() {
    let d = TestDir::new("heldlink");
    let src = d.dir("src");
    let a = d.file("src/a.txt", "a");
    let b = d.file("src/b.txt", "b");
    let dest = d.dir("dest");
    let (release, entered) = super::super::opsdispatch::test_hold_link(&dest);
    let (answered, answers) = channel();
    let (released_tx, released_rx) = channel();
    let dest_path = dest.clone();
    let cache_root = d.join("cache");
    let backend = std::thread::spawn(move || {
        let tb = Tables::load();
        let (events, _events_rx) = crate::backend::events::channel();
        let mut st = State::new(super::super::dirsizeworker::Worker::new(events.clone()));
        st.base = src;
        st.listing.push("a.txt", false);
        st.listing.push("b.txt", false);
        let (results, _done) = channel();
        let pool = Pool::new(
            THUMB_TEST_WORKERS,
            results,
            cache_root.clone(),
            Arc::clone(&tb.aliases),
            Arc::clone(&tb.thumbs),
        );
        let cache = Cache::at(cache_root);
        let (tx, rx) = channel();
        let mut ops = Ops::new(tx);
        let (flash_tx, _flash_rx) = channel();
        let mut flash = flashslot::Ctx::new(flash_tx);
        let (mut watch, mut peeks) = (
            Watch::start(events.clone()),
            PeekWatch::start(events.clone()),
        );
        let mut fsinfo = FsInfo::new(events.clone());
        let poller = super::super::watchpoll::Poller::new(events.clone());
        let link = format!(
            r#"{{"c":"link","rows":[0,1],"dest":"{}","op":"relative"}}"#,
            crate::json::escape(&dest_path.to_string_lossy())
        );
        let mut out = Vec::new();
        for line in [&link, r#"{"c":"paths","rows":[0,1]}"#, &link] {
            assert!(
                handle_line(
                    line,
                    &mut out,
                    &mut st,
                    RequestContext {
                        tb: &tb,
                        pool: &pool,
                        cache: &cache,
                        ops: &mut ops,
                        flash: &mut flash,
                        watch: &mut watch,
                        peeks: &mut peeks,
                        fsinfo: &mut fsinfo,
                        poller: &poller,
                        loop_tx: &events,
                        gate: &mut Gate::new(events.clone())
                    }
                ) == Control::Continue
            );
        }
        answered
            .send((
                std::mem::take(&mut out),
                ops.live.running().is_some(),
                ops.journal.is_empty(),
                ops.pending.is_empty(),
            ))
            .unwrap();
        released_rx
            .recv_timeout(REPLY_DEADLINE)
            .expect("the test releases the held link");
        let landed = rx
            .recv_timeout(REPLY_DEADLINE)
            .expect("the released link reports through the op channel");
        assert!(
            matches!(landed, OpMsg::Linked { .. }),
            "the production link sends Linked"
        );
        report_op(&mut out, &mut ops, landed);
        assert_eq!(
            String::from_utf8_lossy(&out).trim(),
            r#"{"t":"linked","ok":2,"failed":0,"skipped":0}"#
        );
        assert_eq!(ops.journal.len(), 1, "one journal entry covers both links");
        assert!(
            ops.live.running().is_none(),
            "Linked releases the operation slot"
        );
        super::super::opsdispatch::do_undo(&mut out, &mut ops);
        assert!(String::from_utf8_lossy(&out).contains(r#"{"t":"undone","op":"link","ok":true}"#));
    });
    entered
        .recv_timeout(REPLY_DEADLINE)
        .expect("run_link reached the handshake");
    let responsive = answers.recv_timeout(REPLY_DEADLINE);
    drop(release);
    let _ = released_tx.send(());
    backend
        .join()
        .expect("the backend finishes after releasing the held link");
    let (out, running, unjournalled, no_pending) =
        responsive.expect("a held link must leave Request::Paths responsive");
    let lines = String::from_utf8(out).unwrap();
    let mut replies = lines.lines();
    assert_eq!(
        replies.next(),
        Some(
            paths_line(&[
                a.to_string_lossy().to_string(),
                b.to_string_lossy().to_string()
            ])
            .as_str()
        )
    );
    let refused = replies
        .next()
        .expect("the second link is refused while the slot is held");
    assert!(
        refused.contains(r#""t":"error""#) && refused.contains("an operation is already running"),
        "{refused}"
    );
    assert!(
        replies.next().is_none(),
        "a held link emits neither slow nor a premature linked line: {lines}"
    );
    assert!(
        running && unjournalled && no_pending,
        "the link holds the slot, with no slow claim or journal before completion"
    );
    assert!(
        std::fs::symlink_metadata(dest.join("a.txt")).is_err(),
        "undo removed the first link"
    );
    assert!(
        std::fs::symlink_metadata(dest.join("b.txt")).is_err(),
        "undo removed the second link"
    );
    assert!(a.exists() && b.exists(), "undo preserves both sources");
}

// A local window stats inline: an O(directory) copy per scroll breaks load-bearing rule 1.
#[test]
fn a_local_window_stats_inline_with_no_bound_call() {
    crate::backend::iomount::test_reset();
    let d = TestDir::new("windowlocal");
    d.file("a.txt", "a");
    d.file("b.txt", "b");
    let (tx, _rx) = crate::backend::events::channel::<Event>();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(tx));
    st.base = d.path().to_path_buf();
    st.listing.push("a.txt", false);
    st.listing.push("b.txt", false);
    let (metas, _) = window_metas(&mut st, 0, 10).expect("a local window answers");
    assert_eq!(metas.len(), 2, "the window carries its rows");
    assert_eq!(
        crate::backend::iomount::test_calls(),
        0,
        "a local window takes no bound call and clones no listing"
    );
}

// The search root's figures go through the bound, so a dead server answers instead of hanging.
#[test]
fn a_search_root_is_statted_through_the_bound() {
    crate::backend::iomount::test_reset();
    let d = TestDir::new("searchroot");
    let (dev, writable) = search_root_info(d.path()).expect("a live root answers");
    assert_eq!(
        dev,
        crate::backend::fsinfo::dev_of(d.path()),
        "the bound answers the root's own figures"
    );
    assert!(writable, "the sandbox is writable");
    assert_eq!(
        crate::backend::iomount::test_calls(),
        1,
        "the root's stat takes exactly one bound call"
    );
}

#[path = "dest_identity_tests.rs"]
mod dest_identity_tests;
#[path = "sort_size_tests.rs"]
mod sort_size_tests;
