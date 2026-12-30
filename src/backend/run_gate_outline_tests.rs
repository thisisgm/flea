// An undo sent behind a held outline open, driven through the same Loop as run_gate_tests.rs.
use super::*;
use crate::json::field_usize_array;

const UNDO: &str = r#"{"c":"outline","undo":true}"#;

fn ask(l: &mut Loop, line: &str) -> String {
    assert!(l.request(line) == Control::Continue);
    l.said()
}

// Sample input: {"t":"outlinedrew","listing":7,"drawn":[1],"left":[3]}
fn note(said: &str) -> &str {
    said.lines()
        .find(|line| field_str(line, "t").as_deref() == Some("outlinedrew"))
        .expect("a listing after an open says what it drew")
}

// What the window sends once it shows a listing; an answer it passes over gets none of this.
fn adopt(l: &mut Loop, said: &str) {
    let drawn = field_usize_array(note(said), "drawn");
    if !drawn.is_empty() {
        let line = format!(r#"{{"c":"outline","settle":{drawn:?}}}"#);
        assert!(ask(l, &line).is_empty(), "a settle needs no answer");
    }
}

fn mark(l: &mut Loop, name: &str, open: bool) -> String {
    let rows = &l.st.listing;
    let row = (0..rows.len()).find(|&row| rows.name(row) == name);
    let (row, listing) = (row.expect("the row is listed"), l.st.generation);
    let line =
        format!(r#"{{"c":"outline","rows":[{row}],"open":{open},"listing":{listing},"first":10}}"#);
    ask(l, &line)
}

// here/B/A/inside.txt with B open and settled in here.
fn b_settled(tag: &str) -> (Loop, PathBuf, PathBuf) {
    let mut l = Loop::new(tag);
    let here = l.dir.dir("here");
    let b = l.dir.dir("here/B");
    l.dir.dir("here/B/A");
    l.dir.file("here/B/A/inside.txt", "x");
    ask(&mut l, &list(&here));
    let said = mark(&mut l, "B", true);
    adopt(&mut l, &said);
    (l, here, b)
}

#[test]
fn an_outline_open_the_adopted_listing_could_not_read_is_still_taken_back() {
    use std::os::unix::fs::PermissionsExt;
    let (mut l, here, b) = b_settled("rungate-outline-unreadable");
    let a = b.join("A");
    let mode = |bits| std::fs::set_permissions(&a, std::fs::Permissions::from_mode(bits)).unwrap();
    mode(0o000);
    if std::fs::read_dir(&a).is_ok() {
        mode(0o755);
        return;
    }
    let asked = l.st.generation;
    mark(&mut l, "B/A", true);
    let said = ask(&mut l, &list(&b));
    let left = format!(r#""drawn":[],"left":[{asked}]"#);
    assert!(note(&said).contains(&left), "A drew nothing: {said}");
    adopt(&mut l, &said);
    assert_eq!(ask(&mut l, UNDO).trim(), crate::backend::outline::UNDONE);
    mode(0o755);
    let said = ask(&mut l, &list(&b));
    assert!(!said.contains("A/inside.txt"), "A stays closed: {said}");
    let said = ask(&mut l, &list(&here));
    assert!(
        said.contains(r#""B/A""#) && !said.contains("inside.txt"),
        "B stays open around it: {said}"
    );
}

#[test]
fn an_outline_open_that_settled_survives_its_parent_closing_before_the_undo() {
    let (mut l, here, b) = b_settled("rungate-outline-collapse");
    ask(&mut l, &list(&b));
    // The window leaves before this answer, so nothing settles from it.
    mark(&mut l, "A", true);
    let said = ask(&mut l, &list(&here));
    assert!(said.contains("B/A/inside.txt"), "{said}");
    adopt(&mut l, &said);
    let said = mark(&mut l, "B", false);
    assert!(!said.contains("B/A"), "B closes: {said}");
    adopt(&mut l, &said);
    ask(&mut l, UNDO);
    let said = ask(&mut l, &list(&b));
    assert!(said.contains("A/inside.txt"), "A stays open: {said}");
}

#[test]
fn a_deferred_outline_keeps_the_rows_and_the_next_list_draws_it() {
    let (mut l, here, _) = b_settled("rungate-outline-defer");
    let mut held = l.st.generation;
    for open in [false, true] {
        let line = format!(
            r#"{{"c":"outline","rows":[0],"open":{open},"listing":{held},"first":10,"defer":true}}"#
        );
        assert!(ask(&mut l, &line).is_empty(), "nothing is listed yet");
        assert_eq!(l.st.generation, held);
        let said = ask(&mut l, &list(&here));
        assert_eq!(said.contains(r#""B/A""#), open, "{said}");
        assert_eq!(
            field_usize_array(note(&said), "drawn").len(),
            usize::from(open)
        );
        held = l.st.generation;
    }
}

#[test]
fn an_abandoned_outline_open_says_the_same_after_any_number_of_folders() {
    let mut l = Loop::new("rungate-outline-history");
    let root = l.dir.path().to_owned();
    l.dir.dir("A");
    let others: Vec<PathBuf> = (0..64).map(|n| l.dir.dir(&format!("d{n}"))).collect();
    ask(&mut l, &list(&root));
    let asked = l.st.generation;
    mark(&mut l, "A", true);
    for other in &others {
        let said = ask(&mut l, &list(other));
        let left = format!(r#""drawn":[],"left":[{asked}]}}"#);
        assert!(note(&said).ends_with(&left), "{said}");
    }
    ask(&mut l, UNDO);
    let said = ask(&mut l, &list(&root));
    assert!(note(&said).ends_with(r#""drawn":[],"left":[]}"#), "{said}");
    assert!(l.st.outline.open.is_empty());
}

// Sample: B open, A's open held on a stalled share, then the undo and a list; A's answer goes out first and nothing after it holds A.
#[test]
fn an_outline_undo_behind_a_held_open_answers_after_it_and_the_next_list_leaves_it_closed() {
    let mut l = Loop::new("rungate-outline-undo");
    let here = l.dir.dir("here");
    let slow = l.dir.dir("here/A");
    l.dir.file("here/A/late.txt", "a");
    l.dir.dir("here/B");
    l.dir.file("here/B/kept.txt", "b");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let land = |l: &mut Loop| {
        let landed = l.wait(is_list);
        assert!(l.feed(landed) == Control::Continue);
        l.said()
    };
    assert!(l.request(&list(&here)) == Control::Continue);
    land(&mut l);
    let asked = l.st.generation;
    assert!(
        l.request(&format!(
            r#"{{"c":"outline","rows":[1],"open":true,"listing":{asked},"first":10}}"#
        )) == Control::Continue
    );
    let said = land(&mut l);
    assert!(said.contains("B/kept.txt"), "B opens: {said}");
    adopt(&mut l, &said);
    let asked = l.st.generation;
    let hold = scanhold::hold(&text(&slow), Stage::Read);
    assert!(
        l.request(&format!(
            r#"{{"c":"outline","rows":[0],"open":true,"listing":{asked},"first":10}}"#
        )) == Control::Continue
    );
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("A's own scan is out and held at its read");
    assert!(l.request(r#"{"c":"outline","undo":true}"#) == Control::Continue);
    assert!(l.request(&list(&here)) == Control::Continue);
    assert!(l.said().is_empty(), "both wait behind the held scan");
    hold.release();
    let said = land(&mut l);
    drop(hold);
    let kinds: Vec<Option<String>> = said.lines().map(|line| field_str(line, "t")).collect();
    assert_eq!(
        kinds,
        [
            Some("outlinedrew".into()),
            Some("listed".into()),
            Some("rows".into()),
            Some("outlineundone".into())
        ],
        "{said}"
    );
    assert!(
        said.contains("A/late.txt"),
        "the answer before the undo's still holds A: {said}"
    );
    let said = land(&mut l);
    assert!(
        !said.contains("A/late.txt") && said.contains("B/kept.txt"),
        "A closes and B stays: {said}"
    );
    assert!(l.request(&list(&here)) == Control::Continue);
    let said = land(&mut l);
    assert!(
        !said.contains("A/late.txt") && said.contains("B/kept.txt"),
        "a refresh keeps both: {said}"
    );
}

// Sample: A's open held on a stalled share, then Recent's paths and the undo; the paths answer before the undo does.
#[test]
fn a_paths_answer_behind_a_held_open_is_told_from_its_scan_by_its_request_number() {
    paths_behind_a_held_open("rungate-outline-paths", true);
}

// The folder's own metadata could not be read, so neither header has an identity to tell them by.
#[test]
fn a_paths_answer_is_told_from_a_scan_that_names_no_folder_identity() {
    paths_behind_a_held_open("rungate-outline-paths-bare", false);
}

fn paths_behind_a_held_open(tag: &str, identity: bool) {
    let mut l = Loop::new(tag);
    let here = l.dir.dir("here");
    let slow = l.dir.dir("here/A");
    let seen = l.dir.file("here/A/late.txt", "a");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let land = |l: &mut Loop| {
        let landed = l.wait(is_list);
        assert!(l.feed(landed) == Control::Continue);
        l.said()
    };
    assert!(l.request(&list(&here)) == Control::Continue);
    land(&mut l);
    let asked = l.st.generation;
    let hold = scanhold::hold(&text(&slow), Stage::Read);
    assert!(
        l.request(&format!(
            r#"{{"c":"outline","rows":[0],"open":true,"listing":{asked},"first":10}}"#
        )) == Control::Continue
    );
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("A's own scan is out and held at its read");
    let paths = format!(
        r#"{{"c":"listpaths","paths":["{}"],"first":10,"pickerGen":7}}"#,
        text(&seen)
    );
    assert!(l.request(&paths) == Control::Continue);
    assert!(l.request(UNDO) == Control::Continue);
    assert!(l.said().is_empty(), "both wait behind the held scan");
    hold.release();
    let mut landed = l.wait(is_list);
    if let Event::List(done) = &mut landed
        && !identity
    {
        let scan = done.result.as_mut().expect("the held scan reads A");
        scan.listing.base_ino = None;
    }
    assert!(l.feed(landed) == Control::Continue);
    assert!(l.gate.reading(), "the remote history now has its own read");
    let rows = l.wait(|event| matches!(event, Event::Rows(_)));
    assert!(l.feed(rows) == Control::Continue);
    let said = l.said();
    drop(hold);
    let kinds: Vec<_> = said
        .lines()
        .filter_map(|line| field_str(line, "t"))
        .collect();
    assert_eq!(
        kinds,
        [
            "outlinedrew",
            "listed",
            "rows",
            "listed",
            "rows",
            "outlineundone"
        ],
        "{said}"
    );
    // Sample: the scan's own header, then the paths answer's, each as the window's parser reads it.
    assert_eq!(
        headers(&said),
        [(None, identity), (Some(7), false)],
        "{said}"
    );
}

/// The request number and the folder identity of each `listed` line.
fn headers(said: &str) -> Vec<(Option<usize>, bool)> {
    said.lines()
        .filter(|line| field_str(line, "t").as_deref() == Some("listed"))
        .map(|line| flea::protocol::parse_reply_envelope(line).unwrap())
        .map(|header| (header.request, header.folder.identity.is_some()))
        .collect()
}

// A sort names no request, so over "/" its header differs from the paths answer's by the number alone.
#[test]
fn a_sort_header_names_no_request() {
    let mut l = Loop::new("rungate-outline-sort");
    let seen = l.dir.file("seen.txt", "a");
    let paths = format!(
        r#"{{"c":"listpaths","paths":["{}"],"first":10,"pickerGen":7}}"#,
        text(&seen)
    );
    assert!(l.request(&paths) == Control::Continue);
    assert!(l.request(r#"{"c":"sort","by":"name","desc":true}"#) == Control::Continue);
    let said = l.said();
    assert_eq!(headers(&said), [(Some(7), false), (None, false)], "{said}");
}

// Sample: the root listed as request 7, A opened as request 8, the switch turned off, then A closed as request 9.
#[test]
fn an_outline_answer_carries_its_own_request_number_and_never_the_list_before_it() {
    let mut l = Loop::new("rungate-outline-number");
    let here = l.dir.dir("here");
    l.dir.dir("here/A");
    l.dir.file("here/A/inside.txt", "x");
    let first = format!(
        r#"{{"c":"list","path":"{}","first":10,"pickerGen":7}}"#,
        text(&here)
    );
    let said = ask(&mut l, &first);
    assert_eq!(numbers(&said), [Some(7), Some(7)], "{said}");

    let toggle = |l: &mut Loop, open: bool, number: &str| {
        let listing = l.st.generation;
        let line = format!(
            r#"{{"c":"outline","rows":[0],"open":{open},"anchor":0,"listing":{listing},"first":10{number}}}"#
        );
        ask(l, &line)
    };
    let said = toggle(&mut l, true, r#","pickerGen":8"#);
    assert_eq!(numbers(&said), [Some(8), Some(8)], "{said}");
    assert!(said.contains("A/inside.txt"), "A opens: {said}");
    adopt(&mut l, &said);

    // The switch going off can send an undo; A has settled, so it stays open until it is closed by hand.
    assert_eq!(ask(&mut l, UNDO).trim(), crate::backend::outline::UNDONE);
    let said = toggle(&mut l, false, r#","pickerGen":9"#);
    assert_eq!(numbers(&said), [Some(9), Some(9)], "{said}");
    assert!(!said.contains("A/inside.txt"), "A closes: {said}");

    let said = toggle(&mut l, true, "");
    assert_eq!(numbers(&said), [None, None], "{said}");
}

/// The request number on each `listed` and `rows` line, in order.
fn numbers(said: &str) -> Vec<Option<usize>> {
    said.lines()
        .filter(|line| matches!(field_str(line, "t").as_deref(), Some("listed" | "rows")))
        .map(|line| flea::protocol::parse_reply_envelope(line).unwrap().request)
        .collect()
}

// The lines a window sends for f, Ctrl+G twice and a name: a mode between them lists the folder again and ends the session.
#[test]
fn a_mode_sent_over_an_open_session_leaves_its_query_unanswered() {
    let mut l = Loop::new("rungate-outline-strip");
    let here = l.dir.dir("here");
    l.dir.dir("here/A");
    l.dir.file("here/A/inside.txt", "x");
    let named = crate::json::escape(&text(&here));
    let open = format!(r#"{{"c":"searchopen","path":"{named}","folder":"{named}"}}"#);
    let grid = r#"{"c":"outline","enabled":false,"first":10}"#;
    for mode in [None, Some(r#"{"c":"outline","enabled":true,"first":10}"#)] {
        ask(&mut l, &list(&here));
        let said = mark(&mut l, "A", true);
        adopt(&mut l, &said);
        assert!(!ask(&mut l, grid).contains("inside.txt"));
        ask(&mut l, &open);
        let walked = l.landing();
        assert!(l.feed(walked) == Control::Continue);
        l.said();
        if let Some(mode) = mode {
            assert!(ask(&mut l, mode).contains("A/inside.txt"), "listed again");
        }
        let said = ask(
            &mut l,
            r#"{"c":"searchquery","query":"inside","gen":1,"count":10}"#,
        );
        let answered = said.contains(r#""t":"searched""#) && said.contains("inside.txt");
        assert_eq!(answered, mode.is_none(), "{mode:?}: {said}");
    }
}
