use super::*;
use std::io::Write;

fn search(wire: &mut Wire, scope: &Path, count: usize) {
    wire.send(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":7,"count":{count}}}"#,
        path_text(scope)
    ));
    wire.until(|line| kind(line) == "searched");
}

fn ignore_refresh(rule: &str) {
    let f = Fixture::new();
    let scope = f.scope();
    fs::write(scope.join("hit.txt"), b"needle\n").unwrap();
    let mut wire = Wire::new(&f);
    wire.list(&scope, false);
    search(&mut wire, &scope, 2);
    fs::write(scope.join(rule), b"hit.txt\n").unwrap();
    let excluded = wire.settled();
    fs::remove_file(scope.join(rule)).unwrap();
    let included = wire.settled();
    for (batch, count) in [(&excluded, 0), (&included, 1)] {
        let updates: Vec<_> = batch.iter().filter(|line| kind(line) == "searched").collect();
        assert_eq!(updates.len(), 1, "{rule}: {batch:?}");
        assert_eq!(field_usize(updates[0], "gen"), Some(7));
        assert_eq!(field_usize(updates[0], "n"), Some(count));
    }
}

#[test]
fn contents_refresh_on_ignore_rule_changes() {
    if sandboxprobe::skipped() {
        return;
    }
    ignore_refresh(".ignore");
}

#[test]
fn contents_refresh_on_gitignore_rule_changes() {
    if sandboxprobe::skipped() {
        return;
    }
    ignore_refresh(".gitignore");
}

#[test]
fn contents_refresh_on_rgignore_rule_changes() {
    if sandboxprobe::skipped() {
        return;
    }
    ignore_refresh(".rgignore");
}

fn scrolled_window() -> (Fixture, Wire) {
    let f = Fixture::new();
    let scope = f.scope();
    for index in 0..4 {
        fs::write(scope.join(format!("f{index}.txt")), b"needle\n").unwrap();
    }
    let mut wire = Wire::new(&f);
    search(&mut wire, &scope, 1);
    wire.send(r#"{"c":"window","start":2,"count":2}"#);
    wire.until(|line| kind(line) == "rows");
    (f, wire)
}

fn append_nonmatch(path: &Path) {
    fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(b"an extra line\n")
        .unwrap();
}

#[test]
fn contents_refreshes_changed_metadata_in_the_scrolled_window() {
    if sandboxprobe::skipped() {
        return;
    }
    let (f, wire) = scrolled_window();
    append_nonmatch(&f.scope().join("f3.txt"));
    let batch = wire.settled();
    assert_eq!(
        kinds(&batch),
        ["contentsmatches", "listed", "rows", "searched"],
        "{batch:?}"
    );
    assert_eq!(field_usize(&batch[3], "gen"), Some(7));
    assert_eq!(field_usize(&batch[2], "start"), Some(2), "{batch:?}");
    assert!(batch[2].contains(r#""s":21"#), "{batch:?}");
}

#[test]
fn contents_keeps_the_scrolled_window_when_only_offscreen_metadata_changes() {
    if sandboxprobe::skipped() {
        return;
    }
    let (f, wire) = scrolled_window();
    append_nonmatch(&f.scope().join("f0.txt"));
    let batch = wire.settled();
    assert!(batch.is_empty(), "{batch:?}");
    append_nonmatch(&f.scope().join("f2.txt"));
    let batch = wire.settled();
    assert_eq!(kinds(&batch), ["contentsmatches", "listed", "rows", "searched"]);
}
