// Drives the real watch and publication loop independently of bwrap availability.
use super::*;
use crate::backend::contents::{Ask, Done, Outcome, Snapshot};
use flea::ui_logic_file_search::ContentsMatch;
use std::fs;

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
        dev: 1,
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
}
