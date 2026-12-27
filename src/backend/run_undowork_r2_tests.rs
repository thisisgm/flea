// Round-2 regressions: remote-list handoff order, search update deferral, contents/search scope, worker panic guard.
use super::*;

pub(super) fn route_with_search(
    h: &mut Loop,
    jobs: &mut crate::backend::searchjobs::Gate,
    buffered: &mut VecDeque<Event>,
    event: Event,
) -> Control {
    let mut services = Services {
        tb: &h.tb,
        pool: &h.pool,
        cache: &h.cache,
        ops: &mut h.ops,
        flash: &mut h.flash,
        watch: &mut h.watch,
        peeks: &mut h.peeks,
        fsinfo: &mut h.fsinfo,
        poller: &h.poller,
        loop_tx: &h.tx,
    };
    let Some(event) = requests::route_main_event(
        event,
        &mut h.st,
        &mut h.out,
        &mut services,
        &mut h.gate,
        jobs,
        buffered,
    ) else {
        return Control::Continue;
    };
    dispatch_event(event, &mut h.out, &mut h.st, &mut services, &mut h.gate, Some(jobs))
}

fn setup_undo_remote_list_and_mkdir(
    name: &str,
) -> (
    Loop,
    crate::backend::iomount::BodyGuard,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    std::path::PathBuf,
    scanhold::Hold,
) {
    let mut h = Loop::new(name);
    let touched = h.dir.dir("touched");
    let local = h.dir.dir("local");
    let body = crate::backend::iomount::test_hold_body(remote_body(&touched));
    let first = touched.join("first");
    let second = touched.join("second");
    let kept = touched.join("kept");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"first"}}"#,
        touched.display()
    ));
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"second"}}"#,
        touched.display()
    ));
    super::remote_queue_tests::settle(&mut h);
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Queue a remote list of the touched folder followed by a write behind it.
    h.request(&list(&touched));
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#,
        touched.display()
    ));
    assert!(h.said().is_empty());

    let hold = scanhold::hold(&text(&touched), Stage::Read);
    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    assert!(h.feed(Event::Op(done)) == Control::Continue);
    assert!(h.gate.holds(), "replayed remote list must hold the scan gate");
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("scan entered");
    assert!(!second.exists(), "first undo removed second");
    super::remote_queue_tests::settle(&mut h);
    assert!(kept.is_dir(), "mkdir passes the scan the replay started");
    (h, body, touched, local, first, kept, hold)
}

#[test]
fn remote_list_replay_handoff_runs_queued_write_on_folder_switch_and_eof() {
    let (mut h, _body, _touched, local, _first, kept, hold) =
        setup_undo_remote_list_and_mkdir("undo-r2-handoff-switch");

    // Switching to a local folder lets go of the remote scan; the mkdir that passed it stays made.
    h.request(&list(&local));
    assert!(h.feed(Event::Closed) == Control::Quit);
    hold.release();
    assert!(kept.is_dir(), "folder switch + EOF must not drop queued mkdir");
}

#[test]
fn remote_list_replay_handoff_orders_second_undo_after_queued_write() {
    let (mut h, _body, _touched, _local, first, kept, hold) =
        setup_undo_remote_list_and_mkdir("undo-r2-handoff-second-undo");

    // A second undo sent while the replayed remote scan is out must run AFTER kept is made.
    h.request(r#"{"c":"undo"}"#);
    hold.release();
    let listed = h.wait(is_list);
    assert!(h.feed(listed) == Control::Continue);
    drain_undo(&mut h);

    assert!(
        first.is_dir(),
        "second undo must undo kept, never overtake it to delete first"
    );
    assert!(!kept.exists(), "second undo must undo kept");
}

#[test]
fn remote_list_replay_handoff_runs_queued_write_before_quit() {
    let (mut h, _body, _touched, _local, _first, kept, hold) =
        setup_undo_remote_list_and_mkdir("undo-r2-handoff-quit");

    // Quit sent while the replayed remote scan is out waits for its listing and keeps what was made.
    assert!(h.feed(Event::Request(r#"{"c":"quit"}"#.into())) == Control::Continue);
    hold.release();
    let listed = h.wait(is_list);
    assert!(h.feed(listed) == Control::Quit);
    assert!(kept.is_dir(), "quit behind replayed remote scan must not drop queued mkdir");
}

#[test]
fn search_update_events_hold_during_undo_and_replay_after_queued_row_write() {
    let mut h = Loop::new("undo-r2-search-events");
    let mut jobs = crate::backend::searchjobs::Gate::default();
    let mut buffered = VecDeque::new();
    let scope = h.dir.dir("scope");
    let dest = h.dir.dir("dest");
    h.dir.file("scope/alpha.txt", "keep");
    h.dir.file("scope/beta.txt", "made");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"tempdir"}}"#,
        scope.display()
    ));
    let _ = h.said();

    // Open a search session over scope and land a standing query matching alpha.txt.
    route_with_search(
        &mut h,
        &mut jobs,
        &mut buffered,
        Event::Request(format!(
            r#"{{"c":"searchopen","path":"{}","hidden":false}}"#,
            scope.display()
        )),
    );
    let _ = h.said();
    while h.st.search_session.as_ref().is_some_and(|s| s.walking()) {
        std::thread::sleep(Duration::from_millis(5));
    }
    route_with_search(&mut h, &mut jobs, &mut buffered, Event::SearchWalked);
    while jobs.busy() {
        let ev = h.rx.recv_timeout(EVENT_DEADLINE).expect("walk ready");
        route_with_search(&mut h, &mut jobs, &mut buffered, ev);
    }
    route_with_search(
        &mut h,
        &mut jobs,
        &mut buffered,
        Event::Request(r#"{"c":"searchquery","query":"alpha","gen":1,"count":10}"#.into()),
    );
    while jobs.busy() {
        let ev = h.rx.recv_timeout(EVENT_DEADLINE).expect("query ready");
        route_with_search(&mut h, &mut jobs, &mut buffered, ev);
    }
    let answered = h.said();
    assert!(answered.contains("alpha.txt"), "{answered}");
    let stamp = h.st.generation;
    let token = h
        .st
        .search_session
        .as_ref()
        .and_then(|s| s.watch.as_ref().map(|w| w.core.token))
        .unwrap_or(0);

    let (entered, release) = h.ops.undo.hold_next();
    route_with_search(
        &mut h,
        &mut jobs,
        &mut buffered,
        Event::Request(r#"{"c":"undo"}"#.into()),
    );
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Queue a stamped row write against the current listing, then deliver search update events.
    route_with_search(
        &mut h,
        &mut jobs,
        &mut buffered,
        Event::Request(format!(
            r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}","listing":{}}}"#,
            dest.display(),
            stamp
        )),
    );
    h.dir.file("scope/alpha2.txt", "a new match");
    route_with_search(&mut h, &mut jobs, &mut buffered, Event::SearchRefresh);
    route_with_search(&mut h, &mut jobs, &mut buffered, Event::SearchWalked);
    route_with_search(&mut h, &mut jobs, &mut buffered, Event::SearchDelta(token));
    assert!(
        !jobs.busy(),
        "search update events must not start a worker while undo is running"
    );
    assert_eq!(
        h.st.generation, stamp,
        "listing stamp must not advance while undo and queued row write wait"
    );
    assert!(h.said().is_empty(), "no search rows may publish mid-undo");

    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    route_with_search(&mut h, &mut jobs, &mut buffered, Event::Op(done));
    let mut replies = h.said();
    while !replies.contains(r#""t":"transferdone""#) || jobs.busy() || !buffered.is_empty() {
        let ev = if let Some(ev) = buffered.pop_front() {
            ev
        } else if let Ok(op) = h._ops.try_recv() {
            Event::Op(op)
        } else if let Ok(ev) = h.rx.recv_timeout(Duration::from_millis(50)) {
            ev
        } else if let Ok(op) = h._ops.recv_timeout(EVENT_DEADLINE) {
            Event::Op(op)
        } else {
            break;
        };
        route_with_search(&mut h, &mut jobs, &mut buffered, ev);
        replies.push_str(&h.said());
    }
    assert!(
        dest.join("alpha.txt").is_file(),
        "stamped row write must run before held search updates bump the listing stamp: {replies}"
    );
    assert!(
        !replies.contains("the folder changed before this could run"),
        "queued stamped row write must not be refused: {replies}"
    );
    assert!(
        replies.contains(r#""t":"searched""#),
        "held search update must replay after undo and queued writes finish: {replies}"
    );
}

#[test]
fn search_contents_and_legacy_search_wait_when_root_overlaps_active_undo() {
    let mut h = Loop::new("undo-r2-search-contents");
    let parent = h.dir.dir("parent");
    let touched = h.dir.dir("parent/touched");
    let other = h.dir.dir("other");
    h.dir.file("other/needle.txt", "needle");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#,
        touched.display()
    ));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Both searchcontents (on parent tree) and legacy search (on touched) must defer.
    h.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":1,"count":10}}"#,
        parent.display()
    ));
    h.request(&format!(
        r#"{{"c":"search","path":"{}","query":"gone","hidden":false}}"#,
        touched.display()
    ));
    assert!(
        !h.st.contents.busy() && h.st.search.is_none() && h.said().is_empty(),
        "overlapping searchcontents and search must wait for undo"
    );

    // An unrelated legacy search outside the undo scope still starts immediately.
    h.request(&format!(
        r#"{{"c":"search","path":"{}","query":"needle","hidden":false}}"#,
        other.display()
    ));
    assert!(
        h.st.search.is_some(),
        "unrelated legacy search must not wait on undo"
    );
    assert_eq!(h.st.base, other);

    drop(release);
    drain_undo(&mut h);
    let after = h.said();
    assert!(after.contains(r#""t":"undone","op":"mkdir","ok":true"#), "{after}");
    assert!(
        h.st.search.is_some() && h.st.base == other && !h.st.contents.busy(),
        "the newer search stays; the searches it replaced never replay over it"
    );
}

#[test]
fn undo_worker_panic_returns_error_releases_slot_and_replays_queued_writes() {
    let mut h = Loop::new("undo-r2-panic-guard");
    let first = h.dir.join("first");
    let kept = h.dir.join("kept");
    let after = h.dir.join("after");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"first"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();

    h.ops.undo.panic_next();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#,
        h.dir.path().display()
    ));
    assert!(h.said().is_empty());

    drop(release);
    drain_undo(&mut h);
    let reply = h.said();
    assert!(
        reply.contains(r#""t":"error""#) && reply.contains(r#""where":"undo""#),
        "panic in undo worker must report an undo error: {reply}"
    );
    assert!(!h.ops.undo.running(), "undo slot must clear after panic");
    assert!(h.ops.live.running().is_none(), "transfer slot must clear after panic");
    assert!(h.ops.journal.deferred.is_none(), "journal must be restored after panic");
    assert!(first.is_dir(), "panicked undo left first intact");
    assert!(kept.is_dir(), "queued write must still replay after worker panic");

    // Backend stays usable: a later write and undo both succeed.
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"after"}}"#,
        h.dir.path().display()
    ));
    assert!(h.said().contains(r#""t":"made","ok":true"#));
    assert!(after.is_dir());
    h.request(r#"{"c":"undo"}"#);
    drain_undo(&mut h);
    let next_undo = h.said();
    assert!(
        next_undo.contains(r#""t":"undone","op":"mkdir","ok":true"#),
        "subsequent undo must work after a prior worker panic: {next_undo}"
    );
    assert!(!after.exists());
}
