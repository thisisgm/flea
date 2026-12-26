use super::*;

fn drain_undo(h: &mut Loop) {
    let done = h
        ._ops
        .recv_timeout(EVENT_DEADLINE)
        .expect("undo worker reports");
    h.feed(Event::Op(done));
}

#[test]
fn undo_runs_off_the_loop_so_an_unrelated_list_answers_before_undone() {
    let mut h = Loop::new("undo-off-loop");
    let local = h.dir.dir("local");
    h.dir.file("local/a.txt", "hello");
    let created = h.dir.join("made");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"made"}}"#,
        h.dir.path().display()
    ));
    assert!(h.said().contains(r#""t":"made","ok":true"#));
    assert!(created.is_dir());

    h.request(r#"{"c":"undo"}"#);
    let immediate = h.said();
    assert!(
        immediate.is_empty(),
        "undo must run on a worker instead of answering inline on the request loop: {immediate}"
    );
    assert!(h.ops.live.running().is_some());

    h.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        local.display()
    ));
    let listed = h.said();
    assert!(
        listed.contains(r#""t":"listed""#) && listed.contains(r#""t":"rows""#),
        "an unrelated local list must answer before undo lands: {listed}"
    );

    drain_undo(&mut h);
    let undone = h.said();
    assert!(
        undone.contains(r#""t":"undone","op":"mkdir","ok":true"#),
        "{undone}"
    );
    assert!(!created.exists());
}

#[test]
fn two_quick_undos_queue_and_undo_both_steps_in_order() {
    let mut h = Loop::new("undo-two-quick");
    let first = h.dir.join("first");
    let second = h.dir.join("second");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"first"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"second"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();

    let (entered1, release1) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered1
        .recv_timeout(EVENT_DEADLINE)
        .expect("first undo entered");
    // Second Ctrl+Z arrives while the first undo is still in flight.
    h.request(r#"{"c":"undo"}"#);
    let mid = h.said();
    assert!(
        mid.is_empty(),
        "second undo must wait instead of answering already running: {mid}"
    );

    // The second undo is held too, or it could remove `first` before the look below.
    let (_entered2, release2) = h.ops.undo.hold_next();
    drop(release1);
    drain_undo(&mut h);
    let first_reply = h.said();
    assert!(
        first_reply.contains(r#""t":"undone","op":"mkdir","ok":true"#),
        "{first_reply}"
    );
    assert!(!second.exists() && first.exists());
    assert!(h.ops.undo.running(), "second undo started right after first");

    drop(release2);
    drain_undo(&mut h);
    let second_reply = h.said();
    assert!(
        second_reply.contains(r#""t":"undone","op":"mkdir","ok":true"#),
        "{second_reply}"
    );
    assert!(!first.exists() && !h.ops.undo.running());
}

#[test]
fn undo_then_redo_and_write_stay_in_order_behind_inflight_undo() {
    let mut h = Loop::new("undo-order-redo-write");
    let created = h.dir.join("step");
    let next_dir = h.dir.join("after");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"step"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"after"}}"#,
        h.dir.path().display()
    ));
    assert!(h.said().is_empty(), "write queues behind active undo");
    assert!(!next_dir.exists());

    drop(release);
    drain_undo(&mut h);
    let replies = h.said();
    assert!(
        replies.contains(r#""t":"undone","op":"mkdir","ok":true"#),
        "{replies}"
    );
    assert!(replies.contains(r#""t":"made","ok":true"#), "{replies}");
    assert!(!created.exists() && next_dir.is_dir());

    // Now test undo followed immediately by redo.
    let (entered2, release2) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered2
        .recv_timeout(EVENT_DEADLINE)
        .expect("second undo entered");
    h.request(r#"{"c":"redo"}"#);
    assert!(h.said().is_empty(), "redo queues behind active undo");

    drop(release2);
    drain_undo(&mut h);
    let after_undo = h.said();
    assert!(after_undo.contains(r#""t":"undone""#), "{after_undo}");
    assert!(after_undo.contains(r#""t":"redostarted""#), "{after_undo}");
    let redone = h._ops.recv_timeout(EVENT_DEADLINE).expect("redo reports");
    h.feed(Event::Op(redone));
    assert!(h.said().contains(r#""t":"redone""#));
    assert!(next_dir.is_dir());
}

#[test]
fn list_of_touched_folder_waits_for_undo_while_unrelated_list_supersedes_it() {
    let mut h = Loop::new("undo-list-scope");
    let touched = h.dir.dir("touched");
    let other = h.dir.dir("other");
    h.dir.file("other/stay.txt", "ok");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"child"}}"#,
        touched.display()
    ));
    let _ = h.said();

    // Case 1: list of the touched folder waits and sees the post-undo empty folder.
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        touched.display()
    ));
    assert!(
        h.said().is_empty(),
        "list of folder touched by undo must wait for UndoDone"
    );
    drop(release);
    drain_undo(&mut h);
    let replies = h.said();
    assert!(replies.contains(r#""t":"undone""#), "{replies}");
    assert!(
        replies.contains(r#""t":"listed""#) && replies.contains(r#""n":0"#),
        "{replies}"
    );

    // Case 2: queued list of touched folder is superseded by navigating to an unrelated folder.
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"child2"}}"#,
        touched.display()
    ));
    let _ = h.said();
    let (entered2, release2) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered2
        .recv_timeout(EVENT_DEADLINE)
        .expect("second undo entered");
    h.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        touched.display()
    ));
    assert!(h.said().is_empty());
    h.request(&format!(
        r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
        other.display()
    ));
    let other_listed = h.said();
    assert!(
        other_listed.contains(&other.display().to_string()),
        "unrelated list answers immediately: {other_listed}"
    );
    drop(release2);
    drain_undo(&mut h);
    let end = h.said();
    assert!(
        end.contains(r#""t":"undone""#) && !end.contains(r#""t":"listed""#),
        "{end}"
    );
}

#[test]
fn stdin_eof_during_undo_finishes_queued_undo_before_quitting() {
    let mut h = Loop::new("undo-eof-queued");
    let first = h.dir.join("one");
    let second = h.dir.join("two");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"one"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"two"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(r#"{"c":"undo"}"#);
    assert!(h.feed(Event::Closed) == Control::Continue);

    drop(release);
    let done1 = h
        ._ops
        .recv_timeout(EVENT_DEADLINE)
        .expect("first undo done");
    assert!(h.feed(Event::Op(done1)) == Control::Continue);
    let done2 = h
        ._ops
        .recv_timeout(EVENT_DEADLINE)
        .expect("second undo done");
    assert!(h.feed(Event::Op(done2)) == Control::Quit);
    assert!(!first.exists() && !second.exists());
}

#[test]
fn quit_drain_during_undo_waits_for_worker_and_keeps_shared_history_right() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = Loop::new("undo-quit-drain");
    let shared = h.dir.dir("journal");
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o700)).unwrap();
    h.ops.journal.attach_test_shared(shared.clone());

    let made = h.dir.join("made");
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"made"}}"#,
        h.dir.path().display()
    ));
    let _ = h.said();
    assert!(made.is_dir());

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    // Forward op messages onto the loop channel as run() does, then release during drain.
    let (fwd_tx, fwd_rx) = channel();
    let op_rx = std::mem::replace(&mut h._ops, channel().1);
    std::thread::spawn(move || {
        for msg in op_rx {
            if fwd_tx.send(Event::Op(msg)).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        drop(release);
    });
    drain(
        &mut h.out,
        &mut h.st,
        &mut h.ops,
        &mut h.flash,
        &fwd_rx,
        &h.pool,
        &h.cache,
    );
    assert!(h.said().contains(r#""t":"undone","op":"mkdir","ok":true"#));
    assert!(!made.exists());

    // A fresh journal on the same shared directory sees the completed undo in redo.
    let mut other = crate::backend::undo::Journal::new();
    other.attach_test_shared(shared);
    assert_eq!(other.redo_info().unwrap().0, "mkdir");
}

#[test]
fn rows_named_before_an_unrelated_list_still_mean_the_listing_they_were_read_from() {
    let mut h = Loop::new("undo-rows-then-list");
    let shown = h.dir.dir("shown");
    let other = h.dir.dir("other");
    let dest = h.dir.dir("dest");
    h.dir.file("shown/mine.txt", "mine");
    h.dir.file("other/not-mine.txt", "other");
    let list = |path: &std::path::Path| {
        format!(
            r#"{{"c":"list","path":"{}","first":20,"hidden":false}}"#,
            path.display()
        )
    };
    h.request(&format!(
        r#"{{"c":"mkdir","path":"{}","name":"made"}}"#,
        h.dir.path().display()
    ));
    h.request(&list(&shown));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(&format!(
        r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}"}}"#,
        dest.display()
    ));
    h.request(&list(&other));
    let early = h.said();
    assert!(
        early.is_empty(),
        "a list must not renumber rows a waiting write names: {early}"
    );

    drop(release);
    let mut replies = String::new();
    while !replies.contains(r#""t":"transferdone""#) {
        drain_undo(&mut h);
        replies.push_str(&h.said());
    }
    assert!(dest.join("mine.txt").is_file(), "{replies}");
    assert!(!dest.join("not-mine.txt").exists(), "{replies}");
    assert!(
        replies.contains(&other.display().to_string()),
        "the list still answers: {replies}"
    );
}

#[test]
fn quit_during_undo_runs_the_write_that_waits_before_leaving() {
    let mut h = Loop::new("undo-quit-queued");
    let kept = h.dir.join("kept");
    let made = format!(
        r#"{{"c":"mkdir","path":"{}","name":"#,
        h.dir.path().display()
    );
    h.request(&format!(r#"{made}"gone"}}"#));
    let _ = h.said();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    h.request(&format!(r#"{made}"kept"}}"#));
    assert!(h.feed(Event::Request(r#"{"c":"quit"}"#.into())) == Control::Continue);
    drop(release);
    let done = h
        ._ops
        .recv_timeout(EVENT_DEADLINE)
        .expect("undo worker reports");
    assert!(h.feed(Event::Op(done)) == Control::Quit);
    assert!(kept.is_dir() && !h.dir.join("gone").exists());
}

#[path = "run_undowork_scope_tests.rs"]
mod scope_tests;

#[path = "run_undowork_r2_tests.rs"]
mod r2_tests;

#[path = "run_undowork_r3_tests.rs"]
mod r3_tests;

#[path = "run_undowork_rows_tests.rs"]
mod rows_tests;

#[path = "run_undowork_r6_tests.rs"]
mod r6_tests;

#[path = "run_undowork_r7_tests.rs"]
mod r7_tests;

#[path = "run_remote_queue_tests.rs"]
mod remote_queue_tests;
