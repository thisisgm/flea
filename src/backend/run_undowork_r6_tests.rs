// Round-6 regressions: remote contents gate row-order preservation and search routing during Work::Done + active undo.
use super::r2_tests::route_with_search;
use super::r3_tests::contents;
use super::*;
use crate::backend::contents::{Done as ContentsDone, Outcome, Snapshot};
use crate::backend::contentsreq::away::{self, Stage};

struct RemoteContents {
    h: Loop,
    share: PathBuf,
    release: std::sync::mpsc::Sender<()>,
    _body: crate::backend::iomount::BodyGuard,
}

fn is_contents_rows(event: &Event) -> bool {
    matches!(event, Event::ContentsRows(_))
}

fn synthetic_contents(h: &Loop, root: &Path, r#gen: usize, file: &str) -> Event {
    let Event::Contents(real) = h.wait(|event| matches!(event, Event::Contents(_))) else {
        unreachable!()
    };
    let snapshot = Snapshot {
        ask: crate::backend::contents::Ask::parse(&contents(root, r#gen)).unwrap(),
        matches: vec![flea::ui_logic_file_search::ContentsMatch {
            row: 0,
            path: file.into(),
            path_bytes: file.as_bytes().to_vec(),
            line_no: 1,
            line: "needle".into(),
            operable: true,
        }],
        rule_hidden: Default::default(),
        scanned: 1,
        dev: 0,
        root_inode: None,
        writable: true,
        ms: 0.0,
        partial: false,
    };
    Event::Contents(ContentsDone { result: Outcome::Ready(snapshot), ..real })
}

// Remote contents results on `share` are shown (`a.txt` at row 0) while an undo in `local` is held.
fn contents_during_undo(tag: &str) -> RemoteContents {
    let mut h = Loop::new(tag);
    let (share, local) = (h.dir.dir("share"), h.dir.dir("local"));
    h.dir.file("share/a.txt", "needle a");
    h.dir.file("share/b.txt", "needle b");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&share));
    h.request(&contents(&share, 1));
    let done = synthetic_contents(&h, &share, 1, "a.txt");
    h.feed(done);
    assert!(h.st.contents.away.reading(), "remote contents first window leaves the loop");
    let landed = h.wait(is_contents_rows);
    h.feed(landed);
    assert!(h.st.base == share && h.st.contents.held.is_some());
    h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, local.display()));
    let _ = h.said();
    let (entered, release) = h.ops.undo.hold_next();
    h.request(r#"{"c":"undo"}"#);
    entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");
    RemoteContents { h, share, release, _body }
}

fn contents_window_out(s: &mut RemoteContents) -> away::Hold {
    let hold = away::hold(&text(&s.share), Stage::Window);
    s.h.request(r#"{"c":"window","start":0,"count":1}"#);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("contents window entered");
    assert!(s.h.st.contents.away.reading() && s.h.said().is_empty());
    hold
}

fn land_undo(s: &mut RemoteContents) -> Control {
    s.release.send(()).expect("undo worker waits for release");
    let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
    s.h.feed(Event::Op(done))
}

#[test]
fn a_row_write_behind_a_remote_contents_window_runs_before_held_matches() {
    for stamped in [false, true] {
        for undo_lands_first in [true, false] {
            let case = format!("stamped {stamped}, undo lands first {undo_lands_first}");
            let mut s = contents_during_undo("undo-contents-window");
            let hits = s.h.dir.dir("hits");
            s.h.dir.file("hits/not-mine.txt", "needle");
            s.h.request(&contents(&hits, 2));
            assert!(s.h.st.contents.busy(), "unrelated gen-2 contents search starts: {case}");

            let dest = s.h.dir.dir("dest");
            let stamp = if stamped {
                format!(r#","listing":{}"#, s.h.st.generation)
            } else {
                String::new()
            };
            let copy = format!(
                r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}"{stamp}}}"#,
                dest.display()
            );
            let hold = if undo_lands_first {
                s.h.request(&copy);
                contents_window_out(&mut s)
            } else {
                let hold = contents_window_out(&mut s);
                s.h.request(&copy);
                hold
            };
            let gen2 = synthetic_contents(&s.h, &hits, 2, "not-mine.txt");
            s.h.feed(gen2);
            if undo_lands_first {
                assert!(land_undo(&mut s) == Control::Continue);
            }
            hold.release();
            let landed = s.h.wait(is_contents_rows);
            assert!(s.h.feed(landed) == Control::Continue);
            if !undo_lands_first {
                assert_eq!(s.h.st.base, s.share, "gen-2 matches wait for the copy, {case}");
                assert!(land_undo(&mut s) == Control::Continue);
            }
            let mut said = s.h.said();
            assert_eq!(s.h.st.base, hits, "gen-2 lands after the copy starts, {case}: {said}");
            while !said.contains("transferdone") && !said.contains(r#""t":"error""#) {
                let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("copy reports");
                s.h.feed(Event::Op(done));
                said.push_str(&s.h.said());
            }
            assert!(!said.contains(r#""t":"error""#), "stamped copy must not be refused, {case}: {said}");
            assert!(dest.join("a.txt").is_file(), "row 0 of original listing copied, {case}: {said}");
            assert!(!dest.join("not-mine.txt").exists(), "gen-2 match took row 0, {case}: {said}");
        }
    }
}

#[test]
fn held_matches_hand_off_to_listing_gate_when_replayed_list_starts_a_scan() {
    let mut s = contents_during_undo("undo-contents-gate-handoff");
    let (hits, dest) = (s.h.dir.dir("hits"), s.h.dir.dir("dest"));
    s.h.dir.file("hits/not-mine.txt", "needle");
    s.h.request(&contents(&hits, 2));
    let copy = format!(
        r#"{{"c":"transfer","op":"copy","paths":[],"rows":[0],"dest":"{}"}}"#,
        dest.display()
    );
    s.h.request(&copy);
    let hold = contents_window_out(&mut s);
    let gen2 = synthetic_contents(&s.h, &hits, 2, "not-mine.txt");
    s.h.feed(gen2);
    assert!(land_undo(&mut s) == Control::Continue);
    s.h.request(&list(&s.share));
    assert!(s.h.st.contents.away.reading(), "list waits behind unnumbered row request");

    let scan = scanhold::hold(&text(&s.share), scanhold::Stage::Read);
    hold.release();
    let landed = s.h.wait(is_contents_rows);
    assert!(s.h.feed(landed) == Control::Continue);
    scan.entered.recv_timeout(EVENT_DEADLINE).expect("replayed list started remote scan");
    assert!(s.h.gate.holds(), "replayed list holds the listing gate");
    assert!(s.h.st.contents.away.take_held().is_empty(), "held events moved to listing gate");

    let mut said = s.h.said();
    assert!(!said.contains("not-mine.txt"), "gen-2 did not publish ahead of row request: {said}");
    while !said.contains("transferdone") && !said.contains(r#""t":"error""#) {
        let done = s.h._ops.recv_timeout(EVENT_DEADLINE).expect("copy reports");
        s.h.feed(Event::Op(done));
        said.push_str(&s.h.said());
    }
    assert!(dest.join("a.txt").is_file(), "row 0 of original listing copied: {said}");
    assert!(!dest.join("not-mine.txt").exists(), "gen-2 match took row 0: {said}");

    scan.release();
    let listed = s.h.wait(is_list);
    assert!(s.h.feed(listed) == Control::Continue);
    assert_eq!(s.h.st.base, s.share);
    assert!(!s.h.gate.holds() && !s.h.st.contents.away.reading());
}

#[test]
fn search_events_and_queries_wait_during_remote_contents_done_and_active_undo() {
    for let_go in [false, true] {
        let mut h = Loop::new("undo-contents-done-search");
        let (touched, remote, local) = (h.dir.dir("touched"), h.dir.dir("remote"), h.dir.dir("local"));
        h.dir.file("touched/alpha.txt", "alpha");
        h.dir.file("touched/beta.txt", "beta");
        h.dir.file("remote/hit.txt", "needle");
        h.dir.file("local/loc.txt", "local");
        let _body = crate::backend::iomount::test_hold_body(remote_body(&remote));
        h.request(&format!(r#"{{"c":"mkdir","path":"{}","name":"gone"}}"#, touched.display()));
        let root = text(&touched);
        h.st.search_session = Some(Session::open_sync(&root, &root, false));
        let _ = h.said();

        let (entered, release) = h.ops.undo.hold_next();
        h.request(r#"{"c":"undo"}"#);
        entered.recv_timeout(EVENT_DEADLINE).expect("undo entered");

        let (mut jobs, mut buffered) = (crate::backend::searchjobs::Gate::default(), VecDeque::new());
        assert!(
            route_with_search(&mut h, &mut jobs, &mut buffered, Event::Request(contents(&remote, 1)))
                == Control::Continue
        );
        let done_hold = away::hold(&text(&remote), Stage::Done);
        let done_ev = synthetic_contents(&h, &remote, 1, "hit.txt");
        assert!(route_with_search(&mut h, &mut jobs, &mut buffered, done_ev) == Control::Continue);
        done_hold.entered.recv_timeout(EVENT_DEADLINE).expect("remote contents done entered");
        assert!(h.st.contents.away.reading() && !h.gate.holds() && h.st.search_session.is_some());
        let _ = h.said();

        let query = r#"{"c":"searchquery","query":"alpha","gen":2,"count":10}"#.to_string();
        for ev in [Event::SearchWalked, Event::SearchDelta(1), Event::Request(query)] {
            assert!(route_with_search(&mut h, &mut jobs, &mut buffered, ev) == Control::Continue);
            assert!(
                !jobs.busy() && h.said().is_empty() && h.st.search_session.is_some(),
                "search work must stay held while remote contents done and undo run (let_go={let_go})"
            );
        }

        if let_go {
            assert!(
                route_with_search(&mut h, &mut jobs, &mut buffered, Event::Request(list(&local)))
                    == Control::Continue
            );
            let said = h.said();
            assert!(said.contains(r#""t":"listed""#) && said.contains("loc.txt"), "local list opened: {said}");
            assert!(!said.contains(r#""gen":2"#) && !said.contains("alpha.txt"), "stale query ran: {said}");
            assert!(!jobs.busy(), "held search events waited for undo instead of starting a job");
            release.send(()).expect("release undo");
            let undone = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
            assert!(route_with_search(&mut h, &mut jobs, &mut buffered, Event::Op(undone)) == Control::Continue);
            done_hold.release();
            let late = h.wait(is_contents_rows);
            assert!(route_with_search(&mut h, &mut jobs, &mut buffered, late) == Control::Continue);
            assert_eq!(h.st.base, local);
        } else {
            done_hold.release();
            let landed = h.wait(is_contents_rows);
            assert!(route_with_search(&mut h, &mut jobs, &mut buffered, landed) == Control::Continue);
            let said = h.said();
            assert!(said.contains("hit.txt") && h.st.base == remote, "remote contents landed: {said}");
            assert!(!said.contains(r#""gen":2"#) && !said.contains("alpha.txt"), "query raced undo: {said}");
            assert!(!jobs.busy() && h.st.search_session.is_none());
            release.send(()).expect("release undo");
            let undone = h._ops.recv_timeout(EVENT_DEADLINE).expect("undo done");
            assert!(route_with_search(&mut h, &mut jobs, &mut buffered, Event::Op(undone)) == Control::Continue);
        }
    }
}

#[path = "run_undowork_limit_tests.rs"]
mod limit_tests;
