// An undo and a remote folder's sort or window out at once: what waits for either keeps its order and its rows.
use super::r2_tests::route_with_search;
use super::r3_tests::{contents, known_match};
use super::*;

struct Share {
    h: Loop,
    share: PathBuf,
    local: PathBuf,
    release: std::sync::mpsc::Sender<()>,
    _body: crate::backend::iomount::BodyGuard,
}

// `share` is remote and shown, and an undo of a folder made in `local` is out and held.
fn share_during_undo(tag: &str, before: impl FnOnce(&mut Loop, &Path)) -> Share {
    let mut h = Loop::new(tag);
    let (share, local) = (h.dir.dir("share"), h.dir.dir("local"));
    h.dir.file("share/a.txt", "a");
    h.dir.file("share/b.txt", "bbb");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&share));
    h.request(&list(&share));
    let landed = h.wait(is_list);
    h.feed(landed);
    before(&mut h, &share);
    h.request(&made(&local, "gone"));
    let _ = h.said();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    Share { h, share, local, release, _body }
}

fn made(parent: &Path, name: &str) -> String {
    format!(r#"{{"c":"mkdir","path":"{}","name":"{name}"}}"#, parent.display())
}

fn is_rows(event: &Event) -> bool {
    matches!(event, Event::Rows(_))
}

// Holds the share's next read, asks for a window and returns once that read is out.
fn window_out(s: &mut Share) -> scanhold::Hold {
    let hold = scanhold::hold(&text(&s.share), scanhold::Stage::Rows);
    s.h.request(r#"{"c":"window","start":0,"count":1}"#);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("the window is out");
    assert!(s.h.gate.reading() && s.h.said().is_empty());
    hold
}

fn land_undo(s: &mut Share) -> Control {
    s.release.send(()).expect("the undo worker waits for its release");
    let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    s.h.feed(Event::Op(done))
}

#[test]
fn a_write_behind_an_undo_runs_after_the_window_out_lands_and_before_a_closed_stdin_leaves() {
    let mut s = share_during_undo("undo-rows-close", |_, _| {});
    let after = s.local.join("after");
    s.h.request(&made(&s.local, "after"));
    let hold = window_out(&mut s);
    assert!(s.h.feed(Event::Closed) == Control::Continue);
    assert!(land_undo(&mut s) == Control::Continue, "a window is still out");
    assert!(!after.exists(), "the write waits for the window sent behind it");
    hold.release();
    let landed = s.h.wait(is_rows);
    assert!(s.h.feed(landed) == Control::Quit, "nothing is out or waiting");
    let said = s.h.said();
    let at = |line: &str| said.find(line).unwrap_or_else(|| panic!("no {line}: {said}"));
    assert!(at(r#""t":"undone""#) < at(r#""t":"rows""#) && at(r#""t":"rows""#) < at(r#""t":"made""#), "{said}");
    assert!(after.is_dir());
}

#[test]
fn a_list_that_lets_a_window_go_keeps_the_search_whose_rows_wait_for_an_undo() {
    // Both forms number from the listing: the rows named, and Quick Look's pictures from a row on.
    for asked in [r#"{"c":"paths","rows":[1]}"#, r#"{"c":"paths","images":1}"#] {
        let mut s = share_during_undo("undo-rows-search", |h, share| {
            for name in ["a.png", "b.png"] {
                std::fs::write(share.join(name), "png").expect("the sandbox takes a file");
            }
            let root = text(share);
            h.st.search_session = Some(Session::open_sync(&root, &root, false));
            h.request(r#"{"c":"searchquery","query":"png","gen":1,"count":1}"#);
            while h.gate.holds() {
                let landed = h.wait(is_rows);
                h.feed(landed);
            }
            assert_eq!(h.st.listing.len(), 1, "one row of two is shown: {}", h.said());
        });
        s.h.request(&made(&s.local, "after"));
        s.h.request(asked);
        assert!(s.h.ops.undo.rows_waiting(), "{asked} holds the numbering");
        let hold = window_out(&mut s);
        s.h.request(&list(&s.local));
        assert!(s.h.said().is_empty(), "the folder waits behind the rows named first");
        assert!(land_undo(&mut s) == Control::Continue);
        let said = s.h.said();
        let paths = said.lines().find(|line| line.contains(r#""t":"paths""#)).expect("the rows are answered");
        assert!(paths.contains(".png"), "row 1 still names a match past the first window: {said}");
        assert!(said.find(r#""t":"paths""#) < said.find(r#""t":"listed""#), "{said}");
        assert!(s.h.st.base == s.local && s.h.st.search_session.is_none());
        hold.release();
    }
}

// A copy of row 0 of the share, and the found file that must not take its place.
fn copy_of_row_0(s: &Share, stamped: bool) -> (String, PathBuf) {
    let dest = s.h.dir.dir("dest");
    let stamp = if stamped { format!(r#","listing":{}"#, s.h.st.generation) } else { String::new() };
    let line = format!(r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}"{stamp}}}"#, dest.display());
    (line, dest)
}

fn search_out(s: &mut Share) -> PathBuf {
    let hits = s.h.dir.dir("hits");
    s.h.dir.file("hits/not-mine.txt", "needle");
    s.h.request(&contents(&hits, 1));
    assert!(s.h.st.contents.busy(), "a search of an unrelated folder starts at once");
    hits
}

#[test]
fn a_row_write_behind_a_remote_window_runs_before_a_search_that_landed_meanwhile() {
    for stamped in [false, true] {
        for undo_lands_first in [true, false] {
            let case = format!("stamped {stamped}, undo lands first {undo_lands_first}");
            let mut s = share_during_undo("undo-rows-contents", |_, _| {});
            let hits = search_out(&mut s);
            let (copy, dest) = copy_of_row_0(&s, stamped);
            // Sent first the copy waits for the undo, and sent second for the window.
            let hold = if undo_lands_first {
                s.h.request(&copy);
                window_out(&mut s)
            } else {
                let hold = window_out(&mut s);
                s.h.request(&copy);
                hold
            };
            let found = known_match(&s.h, &hits);
            s.h.feed(found);
            if undo_lands_first {
                assert!(land_undo(&mut s) == Control::Continue);
            }
            hold.release();
            let landed = s.h.wait(is_rows);
            assert!(s.h.feed(landed) == Control::Continue);
            if !undo_lands_first {
                assert_eq!(s.h.st.base, s.share, "the matches wait for the copy, {case}");
                assert!(land_undo(&mut s) == Control::Continue);
            }
            let mut said = s.h.said();
            assert_eq!(s.h.st.base, hits, "the matches land after the copy started, {case}: {said}");
            while !said.contains("transferdone") && !said.contains(r#""t":"error""#) {
                let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("the copy reports");
                s.h.feed(Event::Op(done));
                said.push_str(&s.h.said());
            }
            assert!(dest.join("a.txt").is_file(), "{case}: {said}");
            assert!(!dest.join("not-mine.txt").exists(), "the copy took the match, {case}: {said}");
        }
    }
}

// The query replayed with the rows is the newer view, so the matches wait behind it and end with it, as on the main loop.
#[test]
fn a_search_held_for_a_row_request_never_shows_over_a_newer_query_replayed_with_it() {
    let mut s = share_during_undo("undo-rows-query", |h, share| {
        let root = text(share);
        h.st.search_session = Some(Session::open_sync(&root, &root, false));
    });
    let hits = search_out(&mut s);
    let (mut jobs, mut buffered) = (crate::backend::searchjobs::Gate::default(), VecDeque::new());
    let hold = window_out(&mut s);
    s.h.request(r#"{"c":"paths","rows":[0]}"#);
    s.h.request(r#"{"c":"searchquery","query":"txt","gen":2,"count":10}"#);
    let found = known_match(&s.h, &hits);
    s.h.feed(found);
    hold.release();
    let landed = s.h.wait(is_rows);
    assert!(route_with_search(&mut s.h, &mut jobs, &mut buffered, landed) == Control::Continue);
    let mut said = s.h.said();
    assert!(said.contains(r#""t":"paths""#) && said.contains("a.txt"), "{said}");
    let until = Instant::now() + EVENT_DEADLINE;
    while jobs.busy() || !buffered.is_empty() {
        assert!(Instant::now() < until, "the query never answered: {said}");
        let next = buffered.pop_front().or_else(|| s.h.rx.recv_timeout(Duration::from_millis(10)).ok());
        if let Some(event) = next {
            assert!(route_with_search(&mut s.h, &mut jobs, &mut buffered, event) == Control::Continue);
        }
        said.push_str(&s.h.said());
    }
    assert!(said.contains(r#""gen":2"#) && !said.contains("not-mine.txt"), "{said}");
    assert!(s.h.st.base == s.share && s.h.st.search_session.is_some(), "the query's view stays: {said}");
    assert!(land_undo(&mut s) == Control::Continue);
}

// The preview's slot is no listing: a close that waited would land on the text asked for after it.
#[test]
fn closing_a_code_preview_never_waits_behind_an_undo() {
    let mut s = share_during_undo("undo-rows-codeclose", |_, _| {});
    s.h.request(&made(&s.local, "after"));
    let line = r#"{"c":"codeclose","slot":"look"}"#;
    assert!(!s.h.ops.undo.defer_if_needed(&parse_request(line), line, &s.h.st));
    assert!(land_undo(&mut s) == Control::Continue);
    assert!(s.local.join("after").is_dir());
}

// A send reads its files on a worker, so it waits for an undo that may be moving them, whichever way it goes out.
#[test]
fn every_send_waits_behind_an_undo() {
    let mut s = share_during_undo("undo-rows-send", |_, _| {});
    for kind in ["airdrop", "taildrop"] {
        let line = format!(r#"{{"c":"{kind}","peer":"p","name":"P","paths":["/none"],"id":4}}"#);
        assert!(s.h.ops.undo.defer_if_needed(&parse_request(&line), &line, &s.h.st), "{kind}");
        assert_eq!(s.h.ops.undo.take_queued(), [line]);
    }
    assert!(land_undo(&mut s) == Control::Continue);
}
