// Drives the real watch and publication loop independently of bwrap availability.
use super::*;
use crate::backend::contents::{Ask, Done, Outcome, Snapshot};
use flea::ui_logic_file_search::ContentsMatch;
use std::{fs, os::unix::fs::MetadataExt};

fn query(l: &mut Loop, root: &Path, generation: usize) {
    l.st.contents.program = Some(l.dir.join("missing-rg"));
    let path = crate::json::escape(&text(root));
    assert!(l.request(&format!(
        r#"{{"c":"searchcontents","path":"{path}","query":"needle","gen":{generation},"count":1}}"#
    )) == Control::Continue);
}

// Keep the actual worker ticket and watch. Supply the scan result at the chosen point in the loop.
fn completion(l: &Loop, root: &Path, hits: &[&str], generation: usize) -> Done {
    let Event::Contents(mut done) = l.wait(|ev| matches!(ev, Event::Contents(_))) else {
        unreachable!();
    };
    assert!(matches!(done.result, Outcome::Failed(_)), "unused sandbox input");
    let matches = hits.iter().enumerate().map(|(row, &name)| ContentsMatch {
        row,
        path: name.into(),
        path_bytes: name.as_bytes().into(),
        line_no: 1,
        line: fs::read_to_string(root.join(name)).unwrap().lines().next().unwrap().into(),
        operable: true,
    }).collect();
    let identity = fs::metadata(root).unwrap();
    done.result = Outcome::Ready(Snapshot {
        ask: Ask {
            path: text(root),
            query: "needle".into(),
            hidden: false,
            r#gen: generation,
            count: 1,
            picker_filter: None,
        },
        matches,
        rule_hidden: Default::default(),
        scanned: hits.len(),
        dev: identity.dev(),
        root_inode: Some(identity.ino()),
        writable: true,
        ms: 0.0,
        partial: false,
    });
    done
}

fn change(l: &mut Loop, wd: i32) {
    let event = loop {
        let event = l.rx.recv_timeout(EVENT_DEADLINE).expect("the kernel sees the edit");
        if matches!(event, Event::Changed(seen) | Event::HiddenChanged(seen) if seen == wd) {
            break event;
        }
    };
    assert!(l.feed(event) == Control::Continue);
}

fn land(l: &mut Loop, done: Done) -> String {
    assert!(l.feed(Event::Contents(done)) == Control::Continue);
    l.said()
}

#[test]
fn the_listing_has_no_arena_until_the_first_folder_opens() {
    let mut l = Loop::new("idle-listing-arena");
    l.dir.file("first.txt", "first");
    assert_eq!(l.st.listing.names.capacity(), 0);
    assert_eq!(l.st.listing.spans.capacity(), 0);

    assert!(l.request(r#"{"c":"window","start":0,"count":0}"#) == Control::Continue);
    assert_eq!(l.st.listing.names.capacity(), 0);
    assert_eq!(l.st.listing.spans.capacity(), 0);

    assert!(l.request(&list(l.dir.path())) == Control::Continue);
    assert_eq!(l.st.listing.name(0), "first.txt");
}

#[test]
fn initial_contents_replays_one_dirty_scan_after_publication() {
    let mut l = Loop::new("initial-contents-edit");
    let old = l.dir.dir("old");
    let root = l.dir.dir("scope");
    let hit = l.dir.file("scope/hit.txt", "needle before\n");
    assert!(l.request(&list(&old)) == Control::Continue);
    l.said();
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    let wd = first.armed.as_ref().unwrap().0;
    for line in ["needle edited\n", "needle after\n"] {
        fs::write(&hit, line).unwrap();
        change(&mut l, wd);
    }
    assert!(l.out.is_empty());

    assert!(land(&mut l, first).contains("needle before"));
    assert!(l.st.contents.busy(), "the standing generation owes one refresh");
    let refreshed = completion(&l, &root, &["hit.txt"], 7);
    let out = land(&mut l, refreshed);
    assert!(out.contains("needle after") && out.contains(r#""gen":7"#), "{out}");
    assert!(!l.st.contents.busy());
}

fn rg_hits(root: &Path) -> Vec<String> {
    let output = std::process::Command::new("rg")
        .args(["--no-config", "--no-require-git", "--files-with-matches", "--fixed-strings", "needle", "."])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    String::from_utf8(output.stdout).unwrap().lines()
        .map(|name| name.strip_prefix("./").unwrap_or(name).into())
        .collect()
}

#[test]
fn contents_watch_follows_ignore_rules_with_hidden_off() {
    let mut l = Loop::new("contents-ignore-rules");
    let root = l.dir.dir("scope");
    l.dir.file("scope/hit.txt", "needle\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);

    for name in [".ignore", ".gitignore", ".rgignore"] {
        let rule = root.join(name);
        fs::write(&rule, "hit.txt\n").unwrap();
        change(&mut l, wd);
        assert!(l.st.contents.busy(), "{name} must refresh the standing query");
        assert!(rg_hits(&root).is_empty(), "{name}");
        let excluded = completion(&l, &root, &[], 7);
        assert!(land(&mut l, excluded).contains(r#""t":"searched","n":0"#), "{name}");

        fs::remove_file(rule).unwrap();
        change(&mut l, wd);
        assert!(l.st.contents.busy(), "removing {name} must restore the hit");
        let names = rg_hits(&root);
        assert_eq!(names, ["hit.txt"], "{name}");
        let included = completion(&l, &root, &[&names[0]], 7);
        assert!(land(&mut l, included).contains(r#""t":"searched","n":1"#), "{name}");
    }
}

#[test]
fn contents_checks_only_the_landed_scrolled_window_for_metadata() {
    let mut l = Loop::new("contents-scrolled-meta");
    let root = l.dir.dir("scope");
    let head = l.dir.file("scope/a.txt", "needle\n");
    let tail = l.dir.file("scope/b.txt", "needle\n");
    let hits = ["a.txt", "b.txt"];
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &hits, 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);
    assert!(l.request(r#"{"c":"window","start":1,"count":1}"#) == Control::Continue);
    assert!(l.said().contains(r#""t":"rows","start":1"#));

    fs::write(head, "needle\nhead edit\n").unwrap();
    change(&mut l, wd);
    let unchanged = completion(&l, &root, &hits, 7);
    assert!(land(&mut l, unchanged).is_empty());

    fs::write(tail, "needle\ntail edit\n").unwrap();
    change(&mut l, wd);
    let changed = completion(&l, &root, &hits, 7);
    let out = land(&mut l, changed);
    assert!(out.contains(r#""t":"rows","start":1"#) && out.contains(r#""s":17"#), "{out}");
}

#[test]
fn departure_clears_contents_rows_after_root_rename() {
    let mut l = Loop::new("contents-departure");
    let root = l.dir.dir("scope");
    l.dir.file("scope/hit.txt", "needle\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    land(&mut l, first);
    assert_eq!(l.st.listing.len(), 1);

    fs::rename(&root, l.dir.join("moved")).unwrap();
    loop {
        let event = l.rx.recv_timeout(EVENT_DEADLINE).expect("the root departs");
        let gone = matches!(event, Event::Gone(_));
        assert!(l.feed(event) == Control::Continue);
        if gone {
            break;
        }
    }
    assert!(l.said().contains(r#""t":"gone""#));
    assert!(l.st.contents.held.is_none() && l.st.listing.len() == 0);
    assert_eq!(l.st.listing.names.capacity(), 0);
    assert_eq!(l.st.listing.spans.capacity(), 0);
}

#[test]
fn departure_clears_held_contents_arena_before_incoming_results_land() {
    let mut l = Loop::new("contents-departure-incoming");
    let root = l.dir.dir("scope");
    l.dir.file("scope/hit.txt", "needle\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    land(&mut l, first);
    assert_eq!(l.st.listing.len(), 1);

    query(&mut l, &root, 8);
    let incoming = completion(&l, &root, &["hit.txt"], 8);
    fs::rename(&root, l.dir.join("moved")).unwrap();
    // Deliver the scan before the watch event, so publication discovers the departure.
    let out = land(&mut l, incoming);
    assert!(
        out.contains(r#""t":"gone""#) && out.contains(r#""where":"searchcontents""#),
        "{out}"
    );
    assert!(l.st.contents.held.is_none());
    assert_eq!(l.st.listing.names.capacity(), 0);
    assert_eq!(l.st.listing.spans.capacity(), 0);
}

fn same_root_abandoned(request: Option<&str>, terminal: &str) {
    let mut l = Loop::new("contents-same-root-abandoned");
    let root = l.dir.dir("scope");
    l.dir.file("scope/hit.txt", "needle\n");
    assert!(l.request(&list(&root)) == Control::Continue);
    l.said();
    query(&mut l, &root, 7);
    let Event::Contents(failed) = l.wait(|ev| matches!(ev, Event::Contents(_))) else {
        unreachable!();
    };
    assert!(matches!(failed.result, Outcome::Failed(_)));
    l.dir.file("scope/created.txt", "fresh\n");
    change(&mut l, failed.armed.as_ref().unwrap().0);
    assert!(l.said().is_empty(), "the listing is still held during the scan");
    if let Some(request) = request {
        assert!(l.request(request) == Control::Continue);
    }
    let out = land(&mut l, failed);
    assert!(out.contains(terminal), "{out}");
    assert_eq!(out.lines().filter(|line| line.contains(r#""t":"changed""#)).count(), 1, "{out}");
    assert!(!l.st.contents.busy());
    assert!(l.request(&list(&root)) == Control::Continue);
    assert!(l.said().contains("created.txt"));
}

#[test]
fn same_root_contents_cancel_releases_the_listing_notice() {
    same_root_abandoned(Some(r#"{"c":"searchcancel"}"#), r#""cancelled":true"#);
}

#[test]
fn same_root_contents_close_releases_the_listing_notice() {
    same_root_abandoned(Some(r#"{"c":"searchclose"}"#), r#""t":"searchclosed""#);
}

#[test]
fn same_root_contents_failure_releases_the_listing_notice() {
    same_root_abandoned(None, r#""where":"searchcontents""#);
}

#[test]
fn contents_refresh_clamps_a_window_past_the_new_end() {
    let mut l = Loop::new("contents-window-shrink");
    let root = l.dir.dir("scope");
    let names = ["a.txt", "b.txt", "c.txt", "d.txt"];
    for name in names {
        l.dir.file(&format!("scope/{name}"), "needle\n");
    }
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &names, 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);

    assert!(l.request(r#"{"c":"window","start":3,"count":2}"#) == Control::Continue);
    assert!(l.said().contains(r#""t":"rows","start":3"#));
    fs::write(root.join(".ignore"), "c.txt\nd.txt\n").unwrap();
    change(&mut l, wd);
    let refreshed = completion(&l, &root, &names[..2], 7);
    let out = land(&mut l, refreshed);
    assert!(out.contains(r#""t":"rows","start":0"#) && out.contains(r#""n":"b.txt""#), "{out}");
    assert!(out.contains(r#""windowCount":2"#), "{out}");
}

#[test]
fn incoming_contents_root_rename_rejects_the_first_snapshot() {
    let mut l = Loop::new("contents-rename-incoming");
    let old = l.dir.dir("old");
    let root = l.dir.dir("scope");
    l.dir.file("old/kept.txt", "old\n");
    l.dir.file("scope/hit.txt", "needle\n");
    assert!(l.request(&list(&old)) == Control::Continue);
    l.said();
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);

    fs::rename(&root, l.dir.join("moved")).unwrap();
    // Reuse the name with a different directory before the loop sees the watch event.
    fs::create_dir(&root).unwrap();
    let out = land(&mut l, first);
    assert!(out.contains(r#""t":"gone""#) && out.contains(r#""where":"searchcontents""#), "{out}");
    assert!(!out.contains(r#""t":"listed""#), "{out}");
    assert_eq!(l.st.base, old);
    assert!(l.st.contents.held.is_none() && !l.st.contents.busy());
    assert!(l.request(r#"{"c":"window","start":0,"count":1}"#) == Control::Continue);
    assert!(l.said().contains("kept.txt"));
}

#[test]
fn nested_copy_during_initial_contents_scan_reaches_the_standing_generation() {
    let mut l = Loop::new("contents-copy-incoming");
    let root = l.dir.dir("scope");
    let sub = l.dir.dir("scope/sub");
    l.dir.file("scope/sub/hit.txt", "needle\n");
    let source = l.dir.file("second.txt", "needle copied\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["sub/hit.txt"], 7);

    assert!(l.request(&format!(
        r#"{{"c":"transfer","op":"copy","paths":["{}"],"dest":"{}"}}"#,
        crate::json::escape(&text(&source)),
        crate::json::escape(&text(&sub))
    )) == Control::Continue);
    loop {
        let op = l._ops.recv_timeout(EVENT_DEADLINE).expect("the copy completes");
        let done = matches!(op, OpMsg::TransferDone { .. });
        assert!(l.feed(Event::Op(op)) == Control::Continue);
        if done {
            break;
        }
    }
    assert!(l.said().contains(r#""ok":1"#));
    assert!(land(&mut l, first).contains(r#""t":"searched","n":1"#));
    assert!(l.st.contents.busy(), "the completed nested copy owes a refresh");
    let next = completion(&l, &root, &["sub/hit.txt", "sub/second.txt"], 7);
    let out = land(&mut l, next);
    assert!(out.contains(r#""t":"searched","n":2"#) && out.contains(r#""gen":7"#), "{out}");
    assert!(!l.st.contents.busy());
}

#[test]
fn inline_nested_bulkrename_advances_the_standing_contents_once() {
    let mut l = Loop::new("contents-inline-bulkrename");
    let root = l.dir.dir("scope");
    l.dir.dir("scope/sub");
    let hit = l.dir.file("scope/sub/hit.txt", "needle\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["sub/hit.txt"], 7);
    land(&mut l, first);

    assert!(l.request(&format!(
        r#"{{"c":"bulkrename","paths":["{}"],"names":["renamed.txt"]}}"#,
        crate::json::escape(&text(&hit))
    )) == Control::Continue);
    assert!(l.said().contains(r#""ok":1"#));
    assert!(l.st.contents.busy(), "the inline rename owes a refresh");
    let next = completion(&l, &root, &["sub/renamed.txt"], 7);
    let out = land(&mut l, next);
    assert!(out.contains("sub/renamed.txt") && out.contains(r#""gen":7"#), "{out}");
    assert!(!l.st.contents.busy());
}

#[test]
fn contents_publication_preserves_the_poll_baseline() {
    use std::sync::atomic::{AtomicI64, Ordering};

    let mut l = Loop::new("contents-poll-baseline");
    let mtime = Arc::new(AtomicI64::new(1));
    let sampled = Arc::clone(&mtime);
    l.poller = crate::backend::watchpoll::Poller::with_interval(
        l.tx.clone(),
        Arc::new(|_, _| Some("network")),
        Arc::new(move |_| sampled.load(Ordering::Relaxed)),
        EVENT_DEADLINE * 6,
    );
    let root = l.dir.dir("scope");
    let hit = l.dir.file("scope/hit.txt", "needle before\n");
    query(&mut l, &root, 7);
    let first = completion(&l, &root, &["hit.txt"], 7);
    let wd = first.armed.as_ref().unwrap().0;
    land(&mut l, first);
    l.poller.test_finish_round();

    fs::write(hit, "needle edited\n").unwrap();
    change(&mut l, wd);
    let refresh = completion(&l, &root, &["hit.txt"], 7);
    // The server mtime advances after the search read the directory.
    mtime.store(2, Ordering::Relaxed);
    assert!(land(&mut l, refresh).contains("needle edited"));
    l.poller.test_finish_round();
    let events: Vec<_> = l.rx.try_iter().collect();
    let event = events.into_iter().find(|event| matches!(event, Event::PollChanged(path) if path == &root));
    assert!(event.is_some(), "publication must retain the old poll baseline");
    assert!(l.feed(event.unwrap()) == Control::Continue);
    let unchanged = completion(&l, &root, &["hit.txt"], 7);
    assert!(land(&mut l, unchanged).is_empty());
}

#[path = "run_contents_refresh_r4_tests.rs"]
mod first_poll_and_permissions;
