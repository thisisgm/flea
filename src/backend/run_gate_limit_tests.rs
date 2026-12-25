// Regression tests for independent requests, quit grace, and dead-folder recovery during remote scans.
use super::*;
use crate::backend::scanhold::{self, Stage};

// Independent local requests (mkdir, menuaction, permissions, newfile) answer immediately while a remote list scan is held.
#[test]
fn independent_requests_answer_while_a_remote_scan_is_held() {
    let mut l = Loop::new("rungate-limit-indep");
    let remote = l.dir.dir("remote");
    let local = l.dir.dir("local");
    l.dir.file("remote/r.txt", "r");
    let loc_file = l.dir.file("local/a.txt", "a");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote scan reached read");
    assert!(l.gate.holds() && !hold.over());

    let mkdir = format!(
        r#"{{"c":"mkdir","path":"{}","name":"new"}}"#,
        crate::json::escape(&text(&local))
    );
    assert!(l.request(&mkdir) == Control::Continue);
    let made = l.said();
    assert!(
        made.contains(r#""t":"made""#),
        "local mkdir must answer while remote scan is held: {made}"
    );
    assert!(!hold.over(), "remote scan is still held");

    let perms = format!(
        r#"{{"c":"permissions","op":"inspect","id":6,"path":"{}"}}"#,
        crate::json::escape(&text(&loc_file))
    );
    assert!(l.request(&perms) == Control::Continue);
    let perm_out = l.said();
    assert!(
        perm_out.contains(r#""t":"permissions""#) && perm_out.contains(r#""id":6"#),
        "local permissions must answer while remote scan is held: {perm_out}"
    );
    assert!(!hold.over(), "remote scan is still held");

    let newfile = format!(
        r#"{{"c":"newfile","path":"{}","name":"n.txt","id":7}}"#,
        crate::json::escape(&text(&local))
    );
    assert!(l.request(&newfile) == Control::Continue);
    let nf_out = l.said();
    assert!(
        nf_out.contains(r#""t":"menuaction""#) && nf_out.contains(r#""id":7"#),
        "local newfile must answer while remote scan is held: {nf_out}"
    );
    assert!(!hold.over(), "remote scan is still held");

    let snap = format!(
        r#"{{"c":"menuaction","op":"snapshot","id":99,"paths":["{}"]}}"#,
        crate::json::escape(&text(&loc_file))
    );
    assert!(l.request(&snap) == Control::Continue);
    assert!(
        l.gate.next().is_none(),
        "explicit-path menuaction must not be deferred behind the pending remote scan"
    );

    // Row-dependent request still waits behind the pending remote scan.
    assert!(l.request(r#"{"c":"paths","rows":[0]}"#) == Control::Continue);
    assert!(l.said().is_empty(), "paths waits for the remote listing");

    hold.release();
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
    let said = l.said();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines.len(), 3, "listed, rows, then deferred paths: {said}");
    assert_eq!(field_str(lines[0], "t").as_deref(), Some("listed"));
    assert_eq!(field_str(lines[1], "t").as_deref(), Some("rows"));
    assert_eq!(field_str(lines[2], "t").as_deref(), Some("paths"));
}

// An explicit-path op waits behind an already deferred row-indexed op so menu/write order is kept.
#[test]
fn explicit_op_waits_behind_deferred_row_op() {
    let mut l = Loop::new("rungate-limit-op-order");
    let remote = l.dir.dir("remote");
    l.dir.file("remote/r.txt", "r");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote scan reached read");

    assert!(
        l.request(r#"{"c":"menuaction","op":"snapshot","id":5,"rows":[0]}"#) == Control::Continue
    );
    assert!(l.request(r#"{"c":"menuaction","op":"prepareDelete","id":5}"#) == Control::Continue);
    assert!(
        l.said().is_empty(),
        "prepareDelete waits behind deferred snapshot"
    );
    let first = l.gate.next().expect("snapshot deferred");
    let second = l.gate.next().expect("prepareDelete deferred behind it");
    assert!(first.contains(r#""op":"snapshot""#), "{first}");
    assert!(second.contains(r#""op":"prepareDelete""#), "{second}");
    hold.release();
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
}

// Piped list followed at once by quit prints the listing when the scan answers within the quit grace.
#[test]
fn piped_list_then_quit_prints_listing_when_scan_finishes_in_grace() {
    let mut l = Loop::new("rungate-limit-quit-fast");
    let remote = l.dir.dir("remote");
    l.dir.file("remote/r.txt", "r");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote scan reached read");
    assert!(
        l.request(r#"{"c":"quit"}"#) == Control::Continue,
        "quit waits within grace for a live scan"
    );
    assert!(l.gate.holds(), "scan stays pending during grace");
    hold.release();
    let landed = l.wait(is_list);
    assert!(
        l.feed(landed) == Control::Quit,
        "after the listing lands, deferred quit ends the loop"
    );
    let said = l.said();
    assert!(
        said.contains(r#""t":"listed""#) && said.contains("r.txt"),
        "piped list then quit prints the listing: {said}"
    );
}

// When a scan stays held past the quit grace, quit abandons the scan and leaves without leaking stale rows.
#[test]
fn quit_gives_up_a_held_remote_scan_after_grace() {
    let mut l = Loop::new("rungate-limit-quit-timeout");
    let remote = l.dir.dir("remote");
    l.dir.file("remote/r.txt", "r");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote scan reached read");
    assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
    let timeout = l.wait(|event| matches!(event, Event::QuitScan));
    assert!(!hold.over(), "quit grace expired while scan is still held");
    assert!(
        l.feed(timeout) == Control::Quit,
        "quit timeout ends the loop"
    );
    assert!(!l.gate.holds(), "quit released the gate");
    hold.release();
    let late = l.wait(|event| matches!(event, Event::AbandonWatch(_)));
    assert!(l.feed(late) == Control::Continue);
    assert!(
        l.rx.try_recv().map_or(true, |event| !is_list(&event)),
        "abandoned scan emits no Event::List"
    );
}

// Leaving a dead remote folder for a local folder answers at once, and returning once the server answers lists it cleanly.
#[test]
fn leaving_dead_folder_for_local_and_returning_lists_cleanly_without_stale_rows() {
    let mut l = Loop::new("rungate-limit-leave-return");
    let remote = l.dir.dir("remote");
    let local = l.dir.dir("local");
    l.dir.file("remote/r.txt", "r");
    l.dir.file("local/l.txt", "l");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let hold = scanhold::hold(&text(&remote), Stage::Read);

    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("remote scan reached read");

    // Open local folder: answers at once and abandons the dead remote scan.
    assert!(l.request(&list(&local)) == Control::Continue);
    assert!(!l.gate.holds() && !hold.over());
    let loc_out = l.said();
    assert!(
        loc_out.contains(r#""t":"listed""#) && loc_out.contains("l.txt"),
        "local folder opened immediately: {loc_out}"
    );

    // Server comes back: old scan unblocks, emits no stale rows, and returning to remote lists cleanly.
    hold.release();
    let late = l.wait(|event| matches!(event, Event::AbandonWatch(_)));
    assert!(l.feed(late) == Control::Continue);
    assert!(l.said().is_empty() && l.st.base == local);
    drop(hold);

    assert!(l.request(&list(&remote)) == Control::Continue);
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
    let rem_out = l.said();
    assert!(
        rem_out.contains(r#""t":"listed""#) && rem_out.contains("r.txt"),
        "returning to remote folder lists it cleanly: {rem_out}"
    );
}

fn quit_gave_up(event: &Event) -> bool {
    matches!(event, Event::QuitScan)
}

// The grace runs from the quit, so a second scan that starts behind the first cannot restart or stop it.
#[test]
fn quit_grace_covers_a_second_scan_that_goes_silent() {
    let mut l = Loop::new("rungate-limit-quit-second");
    let (remote, second) = (l.dir.dir("remote"), l.dir.dir("remote/second"));
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(400));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    let silent = scanhold::hold(&text(&second), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("first scan reached read");
    l.gate.defer(list(&second));
    assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
    hold.release();
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue, "the second scan is out, so quit still waits");
    silent.entered.recv_timeout(EVENT_DEADLINE).expect("second scan reached read");
    let gave_up = l.wait(quit_gave_up);
    assert!(!silent.over(), "the second scan is still silent");
    assert!(l.feed(gave_up) == Control::Quit);
    silent.release();
}

// A sort or a window out holds quit no longer than a scan does.
#[test]
fn quit_gives_up_a_held_remote_sort_and_window_after_grace() {
    for asked in [r#"{"c":"sort","by":"size","desc":true}"#, r#"{"c":"window","start":0,"count":10}"#] {
        let mut l = Loop::new("rungate-limit-quit-rows");
        let remote = l.dir.dir("remote");
        l.dir.file("remote/r.txt", "r");
        let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
        assert!(l.request(&list(&remote)) == Control::Continue);
        let landed = l.wait(is_list);
        assert!(l.feed(landed) == Control::Continue);
        l.said();
        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let hold = scanhold::hold(&text(&remote), Stage::Rows);
        assert!(l.request(asked) == Control::Continue);
        hold.entered.recv_timeout(EVENT_DEADLINE).expect("the read is out and held");
        assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
        let gave_up = l.wait(quit_gave_up);
        assert!(!hold.over() && l.feed(gave_up) == Control::Quit, "{asked}");
        assert!(!l.gate.holds() && l.said().is_empty(), "{asked}");
        hold.release();
    }
}

// A write accepted before quit outlasts the grace behind a sort or a window, and runs once that read lands.
#[test]
fn quit_lets_a_trash_behind_a_held_remote_window_or_sort_run() {
    for (asked, stale) in [(r#"{"c":"window","start":1,"count":1}"#, false), (r#"{"c":"sort","by":"name","desc":true}"#, true)] {
        let mut l = Loop::new("rungate-limit-quit-write");
        let remote = l.dir.dir("remote");
        let gone = l.dir.file("remote/a.txt", "a");
        l.dir.file("remote/b.txt", "b");
        let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
        assert!(l.request(&list(&remote)) == Control::Continue);
        let landed = l.wait(is_list);
        assert!(l.feed(landed) == Control::Continue);
        l.said();
        // The file leaves first, so the trash that runs moves nothing into a real Trash.
        std::fs::remove_file(gone).expect("the sandbox lets its file go");
        let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
        let hold = scanhold::hold(&text(&remote), Stage::Rows);
        assert!(l.request(asked) == Control::Continue);
        hold.entered.recv_timeout(EVENT_DEADLINE).expect("the read is out and held");
        let trash = format!(r#"{{"c":"trash","rows":[0],"menuId":0,"listing":{}}}"#, l.st.generation);
        assert!(l.request(&trash) == Control::Continue);
        assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
        for _ in 0..2 {
            let gave_up = l.wait(quit_gave_up);
            assert!(l.feed(gave_up) == Control::Continue, "{asked}: the write keeps quit waiting");
            assert!(l.gate.holds() && !hold.over() && l.said().is_empty(), "{asked}");
        }
        drop(hold);
        let mut left = Control::Continue;
        while left == Control::Continue {
            let landed = l.wait(|event| matches!(event, Event::Rows(_)));
            left = l.feed(landed);
        }
        let said = l.said();
        // A sort renumbers the rows, so the trash is refused aloud there instead of dropped.
        let answer = if stale { r#""where":"stale""# } else { r#""t":"trashstarted""# };
        assert!(said.contains(answer), "{asked}: {said}");
        if !stale {
            let done = l._ops.recv_timeout(EVENT_DEADLINE).expect("the trash reports");
            assert!(matches!(done, OpMsg::Trashed { ok: 0, failed: 1, .. }));
        }
    }
}

// Only a write ahead of quit keeps a sort or a window: a scan has no limit of its own, and nothing after quit runs.
#[test]
fn quit_gives_up_reads_with_no_write_ahead_of_it_and_every_scan() {
    let queue = |lines: &[&str]| lines.iter().map(|line| line.to_string()).collect::<std::collections::VecDeque<_>>();
    let waits = |lines: &[&str]| listwork::limit::write_waits(&queue(lines));
    let (trash, quit) = (r#"{"c":"trash","rows":[0],"menuId":0,"listing":1}"#, r#"{"c":"quit"}"#);
    assert!(waits(&[r#"{"c":"window","start":0,"count":9}"#, trash, quit]));
    assert!(waits(&[r#"{"c":"menuaction","op":"settags","id":1,"change":"add","tag":"Red"}"#, quit]));
    assert!(waits(&[r#"{"c":"menuaction","op":"snapshot","id":1,"rows":[0]}"#, r#"{"c":"undo"}"#, quit]));
    assert!(!waits(&[quit, trash]));
    for read in [
        r#"{"c":"window","start":0,"count":9}"#,
        r#"{"c":"paths","rows":[0]}"#,
        r#"{"c":"collisions","id":1,"rows":[0],"dest":"/a"}"#,
        r#"{"c":"menuaction","op":"snapshot","id":1,"rows":[0]}"#,
        r#"{"c":"menuaction","op":"tagstates","id":1}"#,
    ] {
        assert!(!waits(&[read, quit]), "{read}");
    }
    let mut l = Loop::new("rungate-limit-quit-scan-write");
    let remote = l.dir.dir("remote");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    let _grace = listwork::limit::test_hold_quit_wait(Duration::from_millis(40));
    let hold = scanhold::hold(&text(&remote), Stage::Read);
    assert!(l.request(&list(&remote)) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("the scan is out and held");
    assert!(l.request(trash) == Control::Continue && l.request(quit) == Control::Continue);
    let gave_up = l.wait(quit_gave_up);
    assert!(!hold.over() && l.feed(gave_up) == Control::Quit, "a scan ends at the grace");
    hold.release();
}

// Local work passes a sort or a window out, and a write asked after quit never runs.
#[test]
fn local_work_passes_a_held_remote_sort_but_not_a_waiting_quit() {
    let mut l = Loop::new("rungate-limit-rows-indep");
    let (remote, local) = (l.dir.dir("remote"), l.dir.dir("local"));
    l.dir.file("remote/r.txt", "r");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
    assert!(l.request(&list(&remote)) == Control::Continue);
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
    l.said();
    let hold = scanhold::hold(&text(&remote), Stage::Rows);
    assert!(l.request(r#"{"c":"sort","by":"size","desc":true}"#) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("the sort is out and held");
    let mkdir = |name: &str| format!(r#"{{"c":"mkdir","path":"{}","name":"{name}"}}"#, crate::json::escape(&text(&local)));
    assert!(l.request(&mkdir("before")) == Control::Continue);
    let said = l.said();
    assert!(said.contains(r#""t":"made""#) && !hold.over(), "{said}");
    assert!(l.request(r#"{"c":"quit"}"#) == Control::Continue);
    assert!(l.request(&mkdir("after")) == Control::Continue);
    assert!(l.said().is_empty() && local.join("before").is_dir() && !local.join("after").exists());
    hold.release();
}

// A numbered request, a menu cursor and the tag requests all speak of rows, so each waits for the listing.
#[test]
fn requests_that_speak_of_rows_never_pass_a_scan() {
    let none = std::collections::VecDeque::new();
    let passes = |line: &str| listwork::limit::independent(line, &none);
    assert!(passes(r#"{"c":"menuaction","op":"snapshot","id":1,"paths":["/a"]}"#));
    assert!(passes(r#"{"c":"trash","paths":["/a"]}"#));
    for line in [
        r#"{"c":"trash","paths":["/a"],"listing":3}"#,
        r#"{"c":"menuaction","op":"snapshot","id":1,"paths":["/a"],"listing":3}"#,
        r#"{"c":"menuaction","op":"snapshot","id":1,"rows":[],"cursor":0}"#,
        r#"{"c":"menuaction","op":"tagstates","id":1,"paths":["/a"]}"#,
        r#"{"c":"menuaction","op":"settags","id":1,"paths":["/a"]}"#,
    ] {
        assert!(!passes(line), "{line}");
    }
}
