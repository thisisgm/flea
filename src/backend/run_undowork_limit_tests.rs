// Interactions between the undo worker gate (#928) and remote list bypass / quit grace (#934).
use super::super::*;

fn quit_scan(event: &Event) -> bool {
    matches!(event, Event::QuitScan)
}

fn is_rows(event: &Event) -> bool {
    matches!(event, Event::Rows(_))
}

// The rule main has: Ctrl+Z answers at once behind a server that hangs, and quit never drops it.
#[test]
fn undo_redo_and_job_undo_pass_a_held_remote_scan_and_count_as_writes() {
    let empty = VecDeque::new();
    let undo = r#"{"c":"undo"}"#;
    let redo = r#"{"c":"redo"}"#;
    let job_undo = r#"{"c":"jobs","op":"undo","id":1}"#;
    let mkdir = r#"{"c":"mkdir","path":"/tmp/x","name":"a"}"#;
    let quit = r#"{"c":"quit"}"#;

    for op in [undo, redo, job_undo] {
        assert!(listwork::limit::independent(op, &empty), "{op} passes a scan");
        let deferred = VecDeque::from([op.to_string()]);
        assert!(
            !listwork::limit::independent(mkdir, &deferred),
            "later op must wait behind deferred {op}"
        );
        let ahead = VecDeque::from([op.to_string(), quit.to_string()]);
        assert!(
            listwork::limit::write_waits(&ahead),
            "{op} ahead of quit must count as a waiting write"
        );
        let behind = VecDeque::from([quit.to_string(), op.to_string()]);
        assert!(!listwork::limit::write_waits(&behind), "{op} behind quit never runs");
    }

    let mut h = Loop::new("undo-limit-bypass");
    let (remote, local) = (h.dir.dir("remote"), h.dir.dir("local"));
    h.dir.file("remote/r.txt", "r");
    let gone = local.join("gone");
    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, local.display()));
    let _ = h.said();
    assert!(gone.is_dir());

    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(h.request(&list(&remote)) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("scan entered");

    let (entered, release) = h.ops.undo.hold_next();
    assert!(h.request(undo) == Control::Continue);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo starts behind the held scan");
    assert!(h.request(quit) == Control::Continue);
    let gave_up = h.wait(quit_scan);
    assert!(h.feed(gave_up) == Control::Continue, "quit gives up the scan and waits for the undo");
    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    assert!(h.feed(Event::Op(done)) == Control::Quit);
    assert!(!gone.exists() && !hold.over(), "the undo finished while the scan still hung");
    hold.release();
}

#[test]
fn a_write_during_an_undo_waits_for_it_but_not_for_a_held_remote_scan() {
    let mut h = Loop::new("undo-limit-active-bypass");
    let (touched, remote, local) = (h.dir.dir("touched"), h.dir.dir("remote"), h.dir.dir("local"));
    h.dir.file("remote/r.txt", "r");
    let gone = touched.join("gone");
    let late = local.join("late");
    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, touched.display()));
    let _ = h.said();

    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(h.request(&list(&remote)) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("remote scan entered");
    assert!(h.gate.holds() && h.ops.undo.running());

    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"late"}}"#, local.display()));
    assert!(h.said().is_empty() && !late.exists(), "mkdir must not bypass active undo");

    drop(release);
    let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    assert!(h.feed(Event::Op(done)) == Control::Continue);
    assert!(!gone.exists());
    assert!(late.is_dir() && !hold.over(), "mkdir runs after the undo, past the held scan");
    hold.release();
}

#[test]
fn quit_scan_while_undo_runs_abandons_hung_scan_but_waits_for_undo_and_queued_writes() {
    for undo_lands_first in [false, true] {
        let mut h = Loop::new("undo-limit-quitscan");
        let (touched, remote) = (h.dir.dir("touched"), h.dir.dir("remote"));
        h.dir.file("remote/r.txt", "r");
        let gone = touched.join("gone");
        let kept = touched.join("kept");
        h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, touched.display()));
        let _ = h.said();

        let (entered, release) = h.ops.undo.hold_next();
        h.request(r#"{"c":"undo"}"#);
        entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

        // Explicit-path write queues on undo, then an unrelated remote scan passes and hangs.
        h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#, touched.display()));
        assert!(!kept.exists());

        let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let hold = scanhold::hold(&text(&remote), Stage::Read);
        assert!(h.request(&list(&remote)) == Control::Continue);
        hold.entered.recv_timeout(EVENT_DEADLINE).expect("remote scan entered");
        assert!(h.gate.holds() && h.ops.undo.running());

        assert!(h.request(r#"{"c":"quit"}"#) == Control::Continue);

        if undo_lands_first {
            drop(release);
            let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
            assert!(h.feed(Event::Op(done)) == Control::Continue);
            assert!(kept.is_dir(), "queued write runs on UndoDone instead of dying with hung scan");
            let gave_up = h.wait(quit_scan);
            assert!(h.feed(gave_up) == Control::Quit);
        } else {
            let gave_up = h.wait(quit_scan);
            assert!(
                h.feed(gave_up) == Control::Continue,
                "QuitScan must abandon hung scan without dropping active undo"
            );
            assert!(!h.gate.holds() && h.ops.undo.running() && h.ops.undo.closed());
            drop(release);
            let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
            assert!(h.feed(Event::Op(done)) == Control::Quit);
        }

        assert!(!gone.exists(), "active undo finished cleanly");
        assert!(kept.is_dir(), "write queued on undo ran before quit");
        hold.release();
    }
}

#[test]
fn quit_behind_remote_window_waits_for_queued_undo_and_trailing_write() {
    let mut h = Loop::new("undo-limit-window-quit");
    let (remote, local) = (h.dir.dir("remote"), h.dir.dir("local"));
    h.dir.file("remote/r.txt", "r");
    let gone = local.join("gone");
    let kept = local.join("kept");
    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, local.display()));
    let _ = h.said();

    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    assert!(h.request(&list(&remote)) == Control::Continue);
    let landed = h.wait(is_list);
    assert!(h.feed(landed) == Control::Continue);
    let _ = h.said();

    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&remote), Stage::Rows);
    assert!(h.request(r#"{"c":"window","start":0,"count":5}"#) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("remote window entered");

    // The menu names a row, so it waits for the window and keeps the undo and the write in order behind it.
    let menu = r#"{"c":"menuaction","op":"snapshot","id":5,"rows":[0]}"#;
    assert!(h.request(menu) == Control::Continue);
    let (entered, release) = h.ops.undo.hold_next();
    assert!(h.request(r#"{"c":"undo"}"#) == Control::Continue);
    assert!(
        h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"kept"}}"#, local.display()))
            == Control::Continue
    );
    assert!(h.request(r#"{"c":"quit"}"#) == Control::Continue);
    assert!(!h.ops.undo.running() && !kept.exists());

    let gave_up = h.wait(quit_scan);
    assert!(
        h.feed(gave_up) == Control::Continue,
        "remote window stays alive so queued undo and trailing write can run"
    );

    hold.release();
    let rows = h.wait(is_rows);
    assert!(h.feed(rows) == Control::Continue, "quit waits for undo and trailing write");
    entered.recv_timeout(EVENT_DEADLINE).expect("undo started after window landed");
    assert!(h.ops.undo.running() && h.ops.undo.closed() && !kept.exists());

    drop(release);
    let mut control = Control::Continue;
    while h.ops.undo.running() {
        let done = h._ops.recv_timeout(EVENT_DEADLINE).expect("the menu and the undo report");
        control = h.feed(Event::Op(done));
    }
    assert!(control == Control::Quit && !gone.exists() && kept.is_dir());
}
