use super::scan;
use crate::backend::{fifotest, testdir::TestDir};
use flea::bytename::ExactText as _;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::Path;

fn visible_names(path: &Path, show_hidden: bool) -> Vec<String> {
    let (listing, _) = scan(&path.exact_text(), show_hidden).unwrap();
    let mut names: Vec<_> = (0..listing.len())
        .map(|index| listing.name(index).to_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn dot_hidden_is_exact_and_local_to_each_folder() {
    let fixture = TestDir::new("dot-hidden");
    let parent = fixture.dir("parent");
    let child = fixture.dir("parent/sub");
    for name in ["desktop.ini", "Thumbs.db", "other.ini", "kept", " padded "] {
        fixture.file(&format!("parent/{name}"), "");
    }
    fixture.file("parent/sub/desktop.ini", "");
    fixture.file("parent/sub/kept", "");
    let raw_name = OsStr::from_bytes(b"raw-\xff");
    fs::write(parent.join(raw_name), "").unwrap();
    fs::write(
        parent.join(".hidden"),
        b"desktop.ini\r\nThumbs.db\n*.ini\n\n.\n..\nsub/kept\nraw-\xff\x00\nraw-\xff\n padded ",
    )
    .unwrap();

    assert_eq!(visible_names(&parent, false), ["kept", "other.ini", "sub"]);
    let mut all: Vec<_> = [
        " padded ",
        ".hidden",
        "Thumbs.db",
        "desktop.ini",
        "kept",
        "other.ini",
        "sub",
    ]
    .map(str::to_owned)
    .into();
    all.push(flea::bytename::name_text(raw_name.as_bytes()).into_owned());
    all.sort();
    assert_eq!(visible_names(&parent, true), all);
    assert_eq!(visible_names(&child, false), ["desktop.ini", "kept"]);
}

#[test]
fn dot_hidden_ignores_fifos_symlinks_and_oversized_files() {
    let fixture = TestDir::new("dot-hidden-kinds");
    let fifo = fixture.dir("fifo");
    let link = fixture.dir("link");
    let large = fixture.dir("large");
    for kind in ["fifo", "link", "large"] {
        fixture.file(&format!("{kind}/keep"), "");
    }
    fifotest::mkfifo(&fifo.join(".hidden"));
    let outside = fixture.file("outside", "keep\n");
    symlink(outside, link.join(".hidden")).unwrap();
    fixture.file(
        "large/.hidden",
        &format!("keep\n{}", "x".repeat(256 * 1024)),
    );

    assert_eq!(
        fifotest::within("scan with a .hidden fifo", move || {
            visible_names(&fifo, false)
        }),
        ["keep"]
    );
    assert_eq!(visible_names(&link, false), ["keep"]);
    assert_eq!(visible_names(&large, false), ["keep"]);
}

#[test]
fn dot_hidden_accepts_exactly_65536_bytes() {
    const RULE_FILE_LIMIT: usize = 64 * 1024;
    let fixture = TestDir::new("dot-hidden-byte-limit");
    let folder = fixture.dir("folder");
    fixture.file("folder/keep", "");
    let at_limit = format!("keep\n{}", "x".repeat(RULE_FILE_LIMIT - "keep\n".len()));
    fixture.file("folder/.hidden", &at_limit);
    assert!(visible_names(&folder, false).is_empty());

    fixture.file("folder/.hidden", &(at_limit + "x"));
    assert_eq!(visible_names(&folder, false), ["keep"]);
}
