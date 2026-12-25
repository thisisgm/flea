// Regression tests for undo scope accuracy, main-loop search routing, shutdown drain, and list superseding.
use super::*;

fn route_with_search(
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

#[test]
fn empty_scope_fails_closed_and_cross_window_shared_undo_guards_exact_folder() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Loop::new("undo-cross-window");
    assert!(
        h.ops.undo.empty_scope_touches(Path::new("/any/folder")),
        "an empty/unknown scope must fail closed on touches"
    );
    let shared = h.dir.dir("journal");
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o700)).unwrap();
    let touched = h.dir.dir("touched");
    let other = h.dir.dir("other");
    h.dir.file("other/stay.txt", "ok");
    let made = touched.join("from-other-window");
    std::fs::create_dir(&made).unwrap();
    let identity = crate::backend::undo::ItemIdentity::inspect(&made).unwrap();

    // Window A pushes an entry to the shared journal; Window B never saw it locally.
    let mut other_window = crate::backend::undo::Journal::new();
    other_window.attach_test_shared(shared.clone());
    other_window.push(crate::backend::undo::Entry {
        op: "mkdir".into(),
        steps: vec![crate::backend::undo::Step::MadeDir {
            path: made.clone(),
            identity,
        }],
    });

    h.ops.journal.attach_test_shared(shared);
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    h.request(&list(&touched));
    assert!(
        h.said().is_empty(),
        "list of folder touched by cross-window undo must wait"
    );
    h.request(&list(&other));
    let other_reply = h.said();
    assert!(
        other_reply.contains(&other.display().to_string()),
        "unrelated folder still answers immediately: {other_reply}"
    );
    drop(release);
    drain_undo(&mut h);
    let done = h.said();
    assert!(done.contains(r#""t":"undone","op":"mkdir","ok":true"#), "{done}");
    assert!(!made.exists());
}

#[test]
fn permissions_apply_and_out_of_order_reserve_and_refused_job_undo_keep_exact_scope() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Loop::new("undo-scope-order");
    let perm_dir = h.dir.dir("perm_dir");
    let item = h.dir.file("perm_dir/item.txt", "x");
    std::fs::set_permissions(&item, std::fs::Permissions::from_mode(0o644)).unwrap();
    let trash_dir = h.dir.dir("trash_dir");
    let mkdir_dir = h.dir.dir("mkdir_dir");
    let other = h.dir.dir("other");
    h.dir.file("other/stay.txt", "ok");

    // 1. Single permissions apply must guard perm_dir on undo.
    h.request(&format!(
        r#"{{"c":"permissions","op":"inspect","id":1,"path":"{}"}}"#,
        item.display()
    ));
    let _ = h.said();
    h.request(r#"{"c":"permissions","op":"apply","id":1,"mode":"755"}"#);
    assert!(h.said().contains(r#""ok":true"#));
    let (e1, r1) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    e1.recv_timeout(EVENT_DEADLINE).expect("perm undo entered");
    h.request(&list(&perm_dir));
    assert!(h.said().is_empty(), "list of permissions-apply folder must wait");
    drop(r1);
    drain_undo(&mut h);
    assert!(h.said().contains(r#""t":"undone","op":"permissions","ok":true"#));

    // 2. Push an earlier job entry to obtain a real UndoToken that becomes stale once newer ops land.
    let stale_token = h
        .ops
        .journal
        .push_for_job(crate::backend::undo::Entry {
            op: "copy".into(),
            steps: vec![crate::backend::undo::Step::Created {
                path: other.join("stale"),
            }],
        })
        .expect("job undo token");

    // 3. Out-of-order reserve (trash_dir) -> mkdir (mkdir_dir) -> fill (trash_dir):
    //    journal order is [stale, trash_dir, mkdir_dir], so top undo is mkdir_dir!
    h.ops.journal.reserve(77);
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"newer"}}"#,
        mkdir_dir.display()
    ));
    assert!(h.said().contains(r#""t":"made","ok":true"#));
    let dummy = trash_dir.join("older");
    std::fs::create_dir(&dummy).unwrap();
    let dummy_id = crate::backend::undo::ItemIdentity::inspect(&dummy).unwrap();
    h.ops.journal.fill(
        77,
        crate::backend::undo::Entry {
            op: "mkdir".into(),
            steps: vec![crate::backend::undo::Step::MadeDir {
                path: dummy.clone(),
                identity: dummy_id,
            }],
        },
    );

    // 4. A refused UndoToken must not corrupt the scope of the newest entry (mkdir_dir).
    assert!(!crate::backend::opsdispatch::start_undo_matching(
        &mut h.out,
        &mut h.ops,
        Some(stale_token),
    ));
    assert!(h.said().contains("can no longer be undone"));

    let (e2, r2) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    e2.recv_timeout(EVENT_DEADLINE).expect("mkdir undo entered");
    h.request(&list(&mkdir_dir));
    assert!(
        h.said().is_empty(),
        "list of mkdir_dir must wait when reserved trash filled after mkdir"
    );
    h.request(&list(&trash_dir));
    assert!(
        h.said().contains(&trash_dir.display().to_string()),
        "older reserved trash_dir is not the top undo so its list answers immediately"
    );
    drop(r2);
    drain_undo(&mut h);
    let _ = h.said();
    assert!(!mkdir_dir.join("newer").exists() && dummy.is_dir());
}

#[test]
fn main_loop_searchquery_waits_for_active_undo_and_eof_runs_trailing_write() {
    let mut h = Loop::new("undo-search-route-eof");
    for i in 0..40 {
        h.dir.file(&format!("item-{i:02}.txt"), "body");
    }
    let mut jobs = crate::backend::searchjobs::Gate::default();
    let mut buffered = VecDeque::new();
    let open = format!(
        r#"{{"c":"searchopen","path":"{}","folder":"{}","hidden":false}}"#,
        h.dir.path().display(),
        h.dir.path().display()
    );
    assert!(route_with_search(&mut h, &mut jobs, &mut buffered, Event::Request(open)) == Control::Continue);
    let landed = h.landing();
    assert!(route_with_search(&mut h, &mut jobs, &mut buffered, landed) == Control::Continue);
    while jobs.busy() {
        let ev = h.rx.recv_timeout(EVENT_DEADLINE).expect("walk landing finishes");
        assert!(route_with_search(&mut h, &mut jobs, &mut buffered, ev) == Control::Continue);
    }
    let _ = h.said();

    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"undo-target"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();
    assert!(h.dir.join("undo-target").is_dir());

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Nonempty searchquery through the main-loop routing order MUST defer instead of starting search_jobs.
    let q = r#"{"c":"searchquery","query":"undo-target","gen":2,"count":20}"#;
    assert!(
        route_with_search(&mut h, &mut jobs, &mut buffered, Event::Request(q.into()))
            == Control::Continue
    );
    assert!(!jobs.busy(), "searchquery must wait behind active undo, not start worker");
    assert!(h.said().is_empty(), "searchquery must not answer mid-undo");

    // Queue a trailing write and close stdin while undo is still running.
    let kept = h.dir.join("kept-after-search");
    let mk = format!(
        r#"{{"c":"mkdir","path":"{}","name":"kept-after-search"}}"#,
        h.dir.path().display()
    );
    assert!(
        route_with_search(&mut h, &mut jobs, &mut buffered, Event::Request(mk))
            == Control::Continue
    );
    assert!(
        route_with_search(&mut h, &mut jobs, &mut buffered, Event::Closed) == Control::Continue
    );

    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    let mut ctrl = route_with_search(&mut h, &mut jobs, &mut buffered, Event::Op(done));
    assert!(
        ctrl == Control::Continue && jobs.busy(),
        "UndoDone must keep running while search worker holds trailing write"
    );
    let mut all_out = h.said();
    while ctrl == Control::Continue {
        let ev = if let Some(ev) = buffered.pop_front() {
            ev
        } else {
            h.rx.recv_timeout(EVENT_DEADLINE)
                .expect("SearchReady must arrive instead of hanging")
        };
        ctrl = route_with_search(&mut h, &mut jobs, &mut buffered, ev);
        all_out.push_str(&h.said());
    }
    assert!(ctrl == Control::Quit);
    assert!(kept.is_dir(), "trailing write behind searchquery must run before quit: {all_out}");
    assert!(!h.dir.join("undo-target").exists());
    assert!(
        all_out.contains(r#""t":"searched""#) && all_out.contains(r#""n":0"#),
        "replayed searchquery must reflect post-undo tree: {all_out}"
    );
}

#[test]
fn eof_during_undo_with_queued_async_list_quits_when_list_lands() {
    let mut h = Loop::new("undo-eof-async-list");
    let touched = h.dir.dir("touched");
    let _body = crate::backend::iomount::test_hold_body(remote_body(h.dir.path()));
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#,
        touched.display()
    ));
    super::remote_queue_tests::settle(&mut h);
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Queue list of remote touched folder, then EOF.
    h.request(&list(&touched));
    assert!(h.feed(Event::Closed) == Control::Continue);

    let hold = scanhold::hold(&text(&touched), Stage::Read);
    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    assert!(
        h.feed(Event::Op(done)) == Control::Continue,
        "must wait for the async list started during replay"
    );
    assert!(h.gate.holds(), "remote list must now be in flight on gate");
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("async list scan entered");
    hold.release();
    let listed = h.wait(is_list);
    assert!(
        h.feed(listed) == Control::Quit,
        "must quit cleanly once the async list lands instead of hanging"
    );
}

#[test]
fn superseding_queued_list_drops_orphaned_followups_and_keeps_writes() {
    let mut h = Loop::new("undo-supersede-orphans");
    let touched = h.dir.dir("touched");
    let other = h.dir.dir("other");
    h.dir.file("other/a.txt", "1");
    h.dir.file("other/b.txt", "2222");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#,
        touched.display()
    ));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    h.request(&list(&touched));
    h.request(r#"{"c":"sort","by":"size","desc":true}"#);
    h.request(r#"{"c":"window","start":0,"count":10}"#);
    let kept = h.dir.join("kept-write");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"kept-write"}}"#,
        h.dir.path().display()
    ));
    assert!(h.said().is_empty());

    // Navigating to an unrelated folder supersedes the queued list and its orphaned sort/window.
    h.request(&list(&other));
    let other_out = h.said();
    assert!(other_out.contains(&other.display().to_string()), "{other_out}");

    drop(release);
    drain_undo(&mut h);
    let after = h.said();
    assert!(after.contains(r#""t":"undone""#), "{after}");
    assert!(after.contains(r#""t":"made","ok":true"#), "queued write must survive: {after}");
    assert!(
        !after.contains(r#""t":"rows""#) && !after.contains(r#""t":"listed""#),
        "orphaned sort/window from superseded list must not replay against other: {after}"
    );
    assert!(kept.is_dir());
}
