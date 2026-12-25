// A sort or a window of a stalled share, driven through the same Loop as run_gate_tests.rs.
use super::*;

const SORT: &str = r#"{"c":"sort","by":"size","desc":true}"#;
const WINDOW: &str = r#"{"c":"window","start":0,"count":10}"#;

// Only `share` is remote, so the folder beside it is the local tab of the same pane.
struct Pane {
    l: Loop,
    share: PathBuf,
    local: PathBuf,
    _body: crate::backend::iomount::BodyGuard,
}

fn pane(tag: &str) -> Pane {
    let mut l = Loop::new(tag);
    let (share, local) = (l.dir.dir("share"), l.dir.dir("local"));
    l.dir.file("share/a.txt", "a");
    l.dir.file("share/b.txt", "bbb");
    l.dir.file("local/l.txt", "l");
    let _body = crate::backend::iomount::test_hold_body(remote_body(&share));
    assert!(l.request(&list(&share)) == Control::Continue);
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
    assert!(
        l.said().contains(r#""t":"listed""#),
        "the share lands first"
    );
    Pane {
        l,
        share,
        local,
        _body,
    }
}

fn kinds(said: &str) -> Vec<String> {
    said.lines()
        .map(|line| field_str(line, "t").expect("every line names its type"))
        .collect()
}

fn reached(hold: &scanhold::Hold) {
    hold.entered
        .recv_timeout(EVENT_DEADLINE)
        .expect("the read is out and held");
}

// The local folder answers while the share is still held, and what was asked of the share says nothing after it.
fn a_local_folder_answers_past(tag: &str, asked: &[&str]) {
    let Pane {
        mut l,
        share,
        local,
        _body,
    } = pane(tag);
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    for line in asked {
        assert!(l.request(line) == Control::Continue);
    }
    assert!(
        !hold.over(),
        "the request returned to the loop while the share was still held"
    );
    reached(&hold);
    assert!(l.said().is_empty(), "nothing is answered for the share yet");
    assert!(l.request(&list(&local)) == Control::Continue);
    let said = l.said();
    assert!(
        !hold.over(),
        "the local folder answered while the share was still held"
    );
    assert_eq!(
        kinds(&said),
        ["listed", "rows"],
        "the local folder alone: {said}"
    );
    assert_eq!(field_str(&said, "path"), Some(text(&local)), "{said}");
    assert!(!l.gate.holds() && l.st.base == local);
    hold.release();
}

#[test]
fn a_local_folder_answers_while_a_remote_sort_is_held() {
    a_local_folder_answers_past("rungate-rows-sort", &[SORT]);
}

#[test]
fn a_local_folder_answers_while_a_remote_window_is_held() {
    a_local_folder_answers_past("rungate-rows-window", &[WINDOW]);
}

#[test]
fn a_local_folder_answers_while_a_remote_sort_and_its_window_are_held() {
    a_local_folder_answers_past("rungate-rows-both", &[SORT, WINDOW]);
}

#[test]
fn a_local_folder_answers_while_a_remote_window_and_a_sort_are_held() {
    a_local_folder_answers_past("rungate-rows-turned", &[WINDOW, SORT]);
}

// Everything below names the landing itself.
fn is_rows(event: &Event) -> bool {
    matches!(event, Event::Rows(_))
}

// Feeds landings until nothing is out, as the loop does.
fn settle(l: &mut Loop) -> Control {
    while l.gate.holds() {
        let landed = l.wait(is_rows);
        if l.feed(landed) == Control::Quit {
            return Control::Quit;
        }
    }
    Control::Continue
}

#[test]
fn a_late_answer_for_the_folder_left_says_nothing_and_changes_nothing() {
    for asked in [SORT, WINDOW] {
        let Pane {
            mut l,
            share,
            local,
            _body,
        } = pane("rungate-rows-late");
        let hold = scanhold::hold(&text(&share), Stage::Rows);
        l.request(asked);
        reached(&hold);
        l.request(&list(&local));
        l.said();
        let numbering = l.st.generation;
        hold.release();
        let late = l.wait(is_rows);
        assert!(l.feed(late) == Control::Continue);
        assert!(l.said().is_empty(), "the late answer says nothing");
        assert!(l.st.base == local && l.st.listing.len() == 1 && l.st.generation == numbering);
    }
}

// Requests queued behind a sort meet the order it lands, and a change in the folder is said after its answer.
#[test]
fn what_waits_for_a_sort_is_answered_in_order_against_the_rows_it_lands() {
    let Pane {
        mut l,
        share,
        _body,
        ..
    } = pane("rungate-rows-order");
    let stale = l.st.generation;
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    l.request(SORT);
    reached(&hold);
    l.request(r#"{"c":"paths","rows":[0]}"#);
    l.request(&format!(
        r#"{{"c":"trash","rows":[0],"menuId":0,"listing":{stale}}}"#
    ));
    l.request(WINDOW);
    std::fs::create_dir(share.join("burst")).expect("the sandbox takes a folder");
    let burst = l.wait(is_changed);
    l.feed(burst);
    assert!(
        l.said().is_empty(),
        "nothing is answered while the sort is out"
    );
    drop(hold);
    assert!(settle(&mut l) == Control::Continue);
    let said = l.said();
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        kinds(&said),
        ["listed", "changed", "paths", "error", "rows"],
        "{said}"
    );
    assert_eq!(
        lines[2],
        paths_line(&[text(&share.join("b.txt"))]),
        "row 0 is the largest file now: {said}"
    );
    assert_eq!(
        field_str(lines[3], "where").as_deref(),
        Some("stale"),
        "{said}"
    );
    assert!(
        lines[4].find("b.txt") < lines[4].find("a.txt"),
        "the window reads the new order: {said}"
    );
    assert!(share.join("a.txt").exists() && share.join("b.txt").exists());
}

// A client counts one answer for every sort and window, so none is dropped inside the folder.
#[test]
fn every_flip_of_a_slow_folder_answers_and_the_last_one_asked_for_stands() {
    const FLIPS: usize = 20;
    let Pane {
        mut l,
        share,
        _body,
        ..
    } = pane("rungate-rows-flips");
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    for flip in 0..FLIPS {
        l.request(&format!(
            r#"{{"c":"sort","by":"size","desc":{}}}"#,
            flip % 2 == 0
        ));
        l.request(WINDOW);
    }
    reached(&hold);
    drop(hold);
    settle(&mut l);
    let said = l.said();
    assert_eq!(kinds(&said), ["listed", "rows"].repeat(FLIPS), "{said}");
    let last = said.lines().last().expect("the last window");
    assert!(
        last.find("a.txt") < last.find("b.txt"),
        "the last flip asked for ascending sizes: {last}"
    );
    assert_eq!(l.st.listing.name(0), "a.txt");
}

// An older client names no numbering, so its rows may only meet the order they were queued behind.
#[test]
fn a_list_waits_for_a_sort_with_an_unnumbered_row_action_behind_it() {
    let Pane {
        mut l,
        share,
        local,
        _body,
    } = pane("rungate-rows-unnumbered");
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    l.request(SORT);
    reached(&hold);
    l.request(r#"{"c":"paths","rows":[0]}"#);
    l.request(&list(&local));
    assert!(
        l.gate.reading() && l.said().is_empty(),
        "the list waits its turn"
    );
    drop(hold);
    settle(&mut l);
    let said = l.said();
    assert_eq!(
        kinds(&said),
        ["listed", "paths", "listed", "rows"],
        "{said}"
    );
    assert_eq!(
        said.lines().nth(1),
        Some(paths_line(&[text(&share.join("b.txt"))]).as_str())
    );
}

// The refusals a mount past its deadline always gave: a sort and a window one error each, a sort's own rows zeroes first.
#[test]
fn a_mount_that_stops_answering_is_refused_in_the_same_words() {
    let Pane {
        mut l,
        share,
        _body,
        ..
    } = pane("rungate-rows-refused");
    let refused = |where_: &str| {
        error_line(&FleaError {
            where_: where_.into(),
            path: text(&share),
            msg: format!("{} is not responding.", share.display()),
        })
    };
    crate::backend::iomount::mark_stuck(&share);
    l.request(SORT);
    l.request(WINDOW);
    settle(&mut l);
    assert_eq!(
        l.said(),
        format!("{}\n{}\n", refused("sort"), refused("window"))
    );
    crate::backend::iomount::clear_stuck(&share);
    l.request(r#"{"c":"sort","by":"size","desc":true,"first":2}"#);
    let sorted = l.wait(is_rows);
    crate::backend::iomount::mark_stuck(&share);
    l.feed(sorted);
    assert!(
        l.gate.reading(),
        "the sort's first rows are read off the loop too"
    );
    settle(&mut l);
    crate::backend::iomount::clear_stuck(&share);
    let said = l.said();
    assert_eq!(kinds(&said), ["listed", "rows", "error"], "{said}");
    assert_eq!(said.lines().last(), Some(refused("window").as_str()));
}

// Holds what is written until it is flushed, as the process's own output does.
#[derive(Default)]
struct Wire {
    waiting: Vec<u8>,
    sent: Vec<u8>,
}

impl Write for Wire {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.waiting.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.sent.append(&mut self.waiting);
        Ok(())
    }
}

#[test]
fn a_lone_request_of_a_share_is_sent_once_it_lands() {
    let sort_first = r#"{"c":"sort","by":"size","desc":true,"first":2}"#;
    for (asked, answered) in [
        (SORT, &["listed"][..]),
        (sort_first, &["listed", "rows"]),
        (WINDOW, &["rows"]),
    ] {
        let Pane { mut l, _body, .. } = pane("rungate-rows-flush");
        let mut wire = Wire::default();
        l.request(asked);
        while l.gate.holds() {
            let landed = l.wait(is_rows);
            dispatch(
                landed,
                &mut wire,
                &mut l.st,
                &l.tb,
                &l.pool,
                &l.cache,
                &mut l.ops,
                &mut l.flash,
                &mut l.watch,
                &mut l.peeks,
                &mut l.fsinfo,
                &l.poller,
                &l.tx,
                &mut l.gate,
            );
        }
        let sent = String::from_utf8(wire.sent).expect("the wire is UTF-8");
        assert_eq!(kinds(&sent), answered, "{asked}");
        assert!(wire.waiting.is_empty(), "{asked} left lines unsent");
    }
}

#[test]
fn a_closed_input_waits_for_the_sort_and_the_window_it_queued() {
    let Pane {
        mut l,
        share,
        _body,
        ..
    } = pane("rungate-rows-close");
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    l.request(SORT);
    l.request(WINDOW);
    assert!(l.feed(Event::Closed) == Control::Continue);
    drop(hold);
    assert!(settle(&mut l) == Control::Quit);
    assert_eq!(kinds(&l.said()), ["listed", "rows"]);
}

// A walk that lands under a window is announced after it, once, and dropped with the folder when a list leaves.
#[test]
fn a_walk_that_lands_behind_a_window_waits_for_it() {
    for leaves in [false, true] {
        let Pane {
            mut l,
            share,
            local,
            _body,
        } = pane("rungate-rows-walk");
        let root = text(&share);
        l.st.search_session = Some(Session::open_sync(&root, &root, false));
        let hold = scanhold::hold(&root, Stage::Rows);
        l.request(WINDOW);
        reached(&hold);
        l.feed(Event::SearchWalked);
        l.feed(Event::SearchWalked);
        assert!(l.said().is_empty() && l.gate.reading());
        if leaves {
            l.request(&list(&local));
            assert!(!hold.over() && l.st.search_session.is_none());
            assert_eq!(kinds(&l.said()), ["listed", "rows"]);
        } else {
            drop(hold);
            settle(&mut l);
            assert_eq!(kinds(&l.said())[0], "rows");
            assert!(l.st.search_session.is_some());
        }
    }
}

#[path = "run_gate_rows_first_tests.rs"]
mod first;
