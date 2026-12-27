// Contents results that land while an ordinary folder's window holds the listing gate.
use super::*;
use crate::backend::contentsreq::away::{self, Stage as Away};

// The window lands first, then the results publish, and only then does the sort that waited meet them.
#[test]
fn requests_behind_a_window_wait_for_the_results_that_landed_meanwhile() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut l = Loop::new("rungate-contents-join");
    let (share, found) = (l.dir.dir("share"), l.dir.dir("share/found"));
    l.dir.file("share/plain.txt", "plain");
    l.dir.file("share/found/a.txt", "needle a");
    l.dir.file("share/found/b.txt", "needle b");
    let named = crate::json::escape(&text(&found));
    assert!(l.request(&list(&share)) == Control::Continue);
    assert!(l.request(&format!(r#"{{"c":"searchcontents","path":"{named}","query":"needle","hidden":false,"gen":1,"count":10}}"#)) == Control::Continue);
    let results = l.wait(|event| matches!(event, Event::Contents(_)));
    l.said();
    let _body = crate::backend::iomount::test_hold_body(remote_body(&share));
    let window = scanhold::hold(&text(&share), Stage::Rows);
    let first = away::hold(&text(&found), Away::Done);
    assert!(l.request(r#"{"c":"window","start":0,"count":10}"#) == Control::Continue);
    window.entered.recv_timeout(EVENT_DEADLINE).expect("the window is out and held");
    assert!(l.feed(results) == Control::Continue);
    assert!(l.request(r#"{"c":"sort","by":"name","desc":true}"#) == Control::Continue);
    assert!(l.feed(Event::Closed) == Control::Continue);
    window.release();
    let landed = l.wait(|event| matches!(event, Event::Rows(_)));
    assert!(l.feed(landed) == Control::Continue, "the results are still being read");
    first.entered.recv_timeout(EVENT_DEADLINE).expect("the results' first rows are out and held");
    assert!(l.st.contents.away.reading() && !l.gate.holds());
    let before = l.said();
    assert!(before.contains("plain.txt") && !before.contains(r#""t":"listed""#), "the window alone: {before}");
    first.release();
    let published = l.wait(|event| matches!(event, Event::ContentsRows(_)));
    assert!(l.feed(published) == Control::Continue, "the sort that waited is out now");
    let sorted = l.wait(|event| matches!(event, Event::ContentsRows(_)));
    assert!(l.feed(sorted) == Control::Quit, "a closed stdin leaves once everything is answered");
    assert_eq!((l.st.listing.name(0), l.st.listing.name(1)), ("b.txt", "a.txt"), "the sort met the results");
}

#[path = "run_contents_refresh_tests.rs"]
mod refresh;
