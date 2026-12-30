#[path = "backend_atomicity/fixture.rs"]
mod fixture;
mod sandbox {
    pub const BWRAP: &str = "bwrap";
}

#[path = "../src/backend/sandboxprobe.rs"]
mod sandboxprobe;
#[path = "backend_atomicity/contents_refresh.rs"]
mod contents_refresh;
#[path = "backend_atomicity/watch_recovery.rs"]
mod watch_recovery;

use fixture::{Fixture, Wire, kind, kinds, path_text};
use flea::json::{field_bool, field_str, field_usize};
use std::fs;
use std::path::Path;

fn churn(path: &Path, dot: bool, count: usize) {
    let prefix = if dot { ".noise" } else { "zvqk" };
    for index in 0..count {
        let file = path.join(format!("{prefix}-{index:06}"));
        fs::write(&file, b"x").unwrap();
        fs::remove_file(&file).unwrap();
    }
}

#[test]
fn listing_only_invalidates_hidden_names_when_they_are_shown() {
    let f = Fixture::new();
    let mut wire = Wire::new(&f);
    wire.list(&f.scope(), false);
    churn(&f.scope(), true, 1);
    assert!(wire.settled().is_empty());
    wire.list(&f.scope(), true);
    churn(&f.scope(), true, 1);
    assert_eq!(kinds(&wire.settled()), ["changed"]);
    wire.list(&f.scope(), false);
    fs::write(f.scope().join(".hidden"), b"entry\n").unwrap();
    assert_eq!(kinds(&wire.settled()), ["changed"]);
}

#[test]
fn peek_drains_hidden_and_visible_multibuffer_bursts() {
    let f = Fixture::new();
    let deep = f.scope().join("deep");
    fs::create_dir(&deep).unwrap();
    let mut wire = Wire::new(&f);
    wire.list(&f.scope(), false);
    wire.peek(&deep, false);
    wire.pause(|| churn(&deep, true, 2000));
    assert!(wire.settled().is_empty());
    wire.peek(&deep, true);
    wire.pause(|| churn(&deep, true, 2000));
    assert_eq!(kinds(&wire.settled()), ["changed"]);
    assert!(wire.settled().is_empty());
}

fn settled_search(wire: &mut Wire, path: &Path, folder: &Path, query: &str) -> usize {
    wire.list(folder, false);
    wire.send(&format!(
        r#"{{"c":"searchopen","path":"{}","folder":"{}"}}"#,
        path_text(path),
        path_text(folder)
    ));
    wire.until(|line| kind(line) == "searchopened");
    wire.send(&format!(
        r#"{{"c":"searchquery","query":"{query}","gen":7,"count":16}}"#
    ));
    let batch = wire.until(|line| kind(line) == "searched" && !field_bool(line, "walking"));
    batch
        .iter()
        .rev()
        .find(|line| kind(line) == "rows")
        .and_then(|line| field_usize(line, "listing"))
        .unwrap()
}

#[test]
fn recursive_overflow_reports_coverage_without_replacing_rows() {
    let f = Fixture::new();
    let deep = f.scope().join("deep");
    fs::create_dir(&deep).unwrap();
    fs::write(f.scope().join("needle.txt"), b"x").unwrap();
    let mut wire = Wire::new(&f);
    let listing = settled_search(&mut wire, &f.scope(), &f.scope(), "needle");
    let max: usize = fs::read_to_string("/proc/sys/fs/inotify/max_queued_events")
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    wire.pause(|| churn(&deep, false, max / 2 + 1));
    let batch = wire.until(|line| kind(line) == "searchcoverage" || kind(line) == "searched");
    assert_eq!(kinds(&batch), ["searchcoverage"]);
    assert_eq!(
        field_str(&batch[0], "partial_reason").as_deref(),
        Some("watch_overflow")
    );
    assert!(field_bool(&batch[0], "partial"));
    wire.send(r#"{"c":"window","start":0,"count":1}"#);
    let batch = wire.until(|line| kind(line) == "rows");
    assert_eq!(field_usize(batch.last().unwrap(), "listing"), Some(listing));
}

#[test]
fn copy_undo_and_redo_each_publish_a_single_search_transition() {
    let f = Fixture::new();
    let file = f.0.join("needle-own.txt");
    fs::write(&file, b"x").unwrap();
    let mut wire = Wire::new(&f);
    let pane = f.scope().join("pane");
    fs::create_dir(&pane).unwrap();
    settled_search(&mut wire, &f.scope(), &pane, "needle");
    assert!(wire.settled().is_empty());
    wire.send(&format!(
        r#"{{"c":"transfer","op":"copy","paths":["{}"],"dest":"{}"}}"#,
        path_text(&file),
        path_text(&pane)
    ));
    for (command, end, n) in [
        ("", "transferdone", 1),
        ("undo", "undone", 0),
        ("redo", "redone", 1),
    ] {
        if !command.is_empty() {
            wire.send(&format!(r#"{{"c":"{command}"}}"#));
        }
        let mut batch = wire.until(|line| kind(line) == end);
        batch.extend(wire.settled());
        let updates: Vec<_> = batch
            .iter()
            .filter(|line| matches!(kind(line).as_str(), "listed" | "rows" | "searched"))
            .cloned()
            .collect();
        assert_eq!(
            kinds(&updates),
            ["listed", "rows", "searched"],
            "{end}: {batch:?}"
        );
        assert_eq!(field_usize(&updates[2], "n"), Some(n));
        assert!(wire.settled().is_empty());
    }
}

#[test]
fn contents_live_search_updates_and_forgets_a_departed_root() {
    if sandboxprobe::skipped() {
        return;
    }
    let f = Fixture::new();
    let file = f.scope().join("hit.txt");
    fs::write(&file, b"needle before\n").unwrap();
    let mut wire = Wire::new(&f);
    wire.list(&f.scope(), false);
    wire.send(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":7,"count":16}}"#,
        path_text(&f.scope())
    ));
    wire.until(|line| kind(line) == "searched");
    fs::write(&file, b"needle after\n").unwrap();
    let batch = wire.settled();
    assert_eq!(
        kinds(&batch),
        ["contentsmatches", "listed", "rows", "searched"],
        "{batch:?}"
    );
    assert!(batch[0].contains("needle after"));
    fs::write(f.scope().join("unrelated.txt"), b"unrelated").unwrap();
    assert!(wire.settled().is_empty());
    fs::rename(f.scope(), f.0.join("moved")).unwrap();
    assert_eq!(kinds(&wire.settled()), ["gone"]);
    wire.send(r#"{"c":"window","start":0,"count":16}"#);
    let batch = wire.until(|line| kind(line) == "rows");
    assert!(batch.last().unwrap().contains(r#""rows":[]"#));
}

#[test]
fn listing_owns_the_path_when_a_peek_overlaps_it() {
    let f = Fixture::new();
    let mut wire = Wire::new(&f);
    wire.list(&f.scope(), false);
    wire.peek(&f.scope(), false);
    fs::write(f.scope().join("new.txt"), b"x").unwrap();
    assert_eq!(kinds(&wire.settled()), ["changed"]);
    fs::rename(f.scope(), f.0.join("moved")).unwrap();
    assert_eq!(kinds(&wire.settled()), ["gone"]);
}

#[test]
fn pinned_forget_does_not_replace_shelf_state() {
    use std::os::unix::fs::MetadataExt;
    let f = Fixture::new();
    let file = f.scope().join("pin.txt");
    fs::write(&file, b"x").unwrap();
    f.shelf("pin", &[&file]);
    let pile = f.0.join("state/omarchy/flea-shelf/shelf.json");
    let commits = PileCommits::new(pile.parent().unwrap());
    let inode = pile.metadata().unwrap().ino();
    let held = fs::File::open(&pile).unwrap();
    f.shelf("forget", &[&file]);
    let forget_inode = pile.metadata().unwrap().ino();
    let forget_commits = commits.count();
    drop(held);
    let dest = f.0.join("moved");
    fs::create_dir(&dest).unwrap();
    f.shelf("move", &[&dest, &file]);
    let moved = dest.join("pin.txt");
    assert!(moved.exists());
    assert!(
        fs::read_to_string(pile)
            .unwrap()
            .contains(&path_text(&moved))
    );
    assert_eq!((forget_inode, forget_commits, commits.count()), (inode, 0, 1));
}

struct PileCommits(std::os::fd::OwnedFd);

impl PileCommits {
    fn new(parent: &Path) -> Self {
        use std::os::{fd::FromRawFd, unix::ffi::OsStrExt};
        let path = std::ffi::CString::new(parent.as_os_str().as_bytes()).unwrap();
        // SAFETY: inotify_init1 takes only the flags and returns a new descriptor or an error.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        assert!(fd >= 0);
        // SAFETY: fd is a newly opened descriptor whose ownership transfers to OwnedFd.
        let owned = unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) };
        // SAFETY: owned keeps fd open and path is a live NUL-terminated CString.
        assert!(unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_MOVED_TO) } >= 0);
        Self(owned)
    }

    fn count(&self) -> usize {
        use std::os::fd::AsRawFd;
        let mut buf = [0u8; 4096];
        // SAFETY: self owns the open descriptor and buf is writable for buf.len() bytes.
        let got = unsafe { libc::read(self.0.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
        if got < 0 {
            assert_eq!(
                std::io::Error::last_os_error().kind(),
                std::io::ErrorKind::WouldBlock
            );
            return 0;
        }
        let mut events = &buf[..got as usize];
        let mut count = 0;
        while !events.is_empty() {
            let len = u32::from_ne_bytes(events[12..16].try_into().unwrap()) as usize;
            let (event, rest) = events.split_at(16 + len);
            count += usize::from(event[16..].starts_with(b"shelf.json\0"));
            events = rest;
        }
        count
    }
}

#[path = "backend_atomicity/overflow.rs"]
mod overflow;
