// Regression tests for 246..=255-byte filenames in home Trash, topdir Trash and Replace.
use super::*;
use crate::backend::{
    testdir::TestDir,
    topdirtrash, trash,
    undo::{Entry as UndoEntry, Journal, Step},
};
use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::rc::Rc;

const NAME_MAX: usize = 255;

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        set_test_trash_root(None);
        topdirtrash::test_set_mount_body(None);
        trash::STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

fn setup_no_gio(trash_root: &Path) -> (Guard, Rc<RefCell<usize>>) {
    set_test_trash_root(Some(trash_root.to_path_buf()));
    trash::test_reset_list_calls();
    let spawns = Rc::new(RefCell::new(0usize));
    let count = Rc::clone(&spawns);
    trash::STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(Rc::new(move |_: &[&str]| {
            *count.borrow_mut() += 1;
            None
        }));
    });
    (Guard, spawns)
}

fn make_name(kind: &str, len: usize) -> OsString {
    let bytes = match kind {
        "ascii" => [vec![b'a'; len - 4], b".txt".to_vec()].concat(),
        "noext" => vec![b'a'; len],
        "dotfile" => [b".".to_vec(), vec![b'd'; len - 1]].concat(),
        "utf8_3" => {
            let (ch, stem) = ("\u{4e2d}".as_bytes(), len - 4);
            [vec![b'x'; stem % 3], ch.repeat(stem / 3), b".txt".to_vec()].concat()
        }
        "utf8_4" => {
            let (ch, stem) = ("\u{10348}".as_bytes(), len - 4);
            [vec![b'x'; stem % 4], ch.repeat(stem / 4), b".txt".to_vec()].concat()
        }
        "utf8_4_longext" => {
            let mut out = "\u{10348}.".as_bytes().to_vec();
            out.extend(std::iter::repeat_n(b'x', len - out.len()));
            out
        }
        "invalid_utf8" => {
            let stem = len - 4;
            let mut out = vec![0xff; 40];
            out.extend("\u{e9}".as_bytes().repeat((stem - 40) / 2));
            out.resize(stem, b'z');
            out.extend(b".txt");
            out
        }
        "invalid_cont" => [vec![0x80; len - 4], b".txt".to_vec()].concat(),
        "long_ext" => [b"s.".to_vec(), vec![b'x'; len - 2]].concat(),
        other => panic!("unknown kind {other}"),
    };
    assert_eq!(bytes.len(), len);
    OsString::from_vec(bytes)
}

fn info_recorded_path(info_file: &Path) -> Vec<u8> {
    let body = std::fs::read_to_string(info_file).expect("read .trashinfo");
    let raw = body
        .lines()
        .find_map(|l| l.strip_prefix("Path="))
        .expect("Path= line");
    crate::paths::percent_decode_bytes(raw)
}

#[test]
fn home_trash_handles_245_to_255_byte_names_without_gio_and_undo_restores_full_name() {
    let d = TestDir::new("longname-home");
    let (xdg, work) = (d.dir("xdg"), d.dir("work"));
    let trash_root = xdg.join("Trash");
    let (_g, spawns) = setup_no_gio(&trash_root);
    let kinds = [
        ("ascii", true, true),
        ("noext", true, false),
        ("dotfile", true, false),
        ("utf8_3", true, true),
        ("utf8_4", true, true),
        ("utf8_4_longext", true, false),
        ("invalid_utf8", false, true),
        ("invalid_cont", false, true),
        ("long_ext", true, false),
    ];

    for len in [245usize, 246, 255] {
        for (kind, expect_utf8, expect_txt) in kinds {
            let name = make_name(kind, len);
            let path = work.join(&name);
            let payload = format!("{kind}-{len}");
            std::fs::write(&path, &payload).unwrap();

            let (entries, failed, err) = trash::trash(std::slice::from_ref(&path));
            assert_eq!(
                (entries.len(), failed, err.as_str(), *spawns.borrow()),
                (1, 0, "", 0),
                "{kind}/{len} must trash in-process with zero gio spawns"
            );
            assert!(!path.exists());

            let files: Vec<OsString> = std::fs::read_dir(trash_root.join("files"))
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(files.len(), 1);
            let tname = &files[0];
            assert!(tname.len() + ".trashinfo".len() <= NAME_MAX);
            if len <= 245 {
                assert_eq!(tname, &name, "{kind}/{len} <= 245 keeps exact Trash name");
            }
            if expect_utf8 {
                assert!(
                    tname.to_str().is_some(),
                    "{kind}/{len} cuts on UTF-8 boundary"
                );
            }
            if expect_txt {
                assert!(
                    tname.as_bytes().ends_with(b".txt"),
                    "{kind}/{len} keeps .txt"
                );
            }
            let info_path = trash_root.join("info").join(info_name(tname));
            assert!(info_path.is_file());
            assert_eq!(info_recorded_path(&info_path), path.as_os_str().as_bytes());

            let mut journal = Journal::new();
            journal.push(UndoEntry {
                op: "trash".into(),
                steps: vec![Step::Trashed(entries[0].clone())],
            });
            journal.undo().expect("undo restores full original name");
            assert_eq!(*spawns.borrow(), 0);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), payload);
            std::fs::remove_file(&path).unwrap();
        }
    }
}

#[test]
fn topdir_trash_handles_245_to_255_byte_names_and_restores_full_name() {
    let d = TestDir::new("longname-topdir");
    let vol = d.dir("vol").canonicalize().unwrap();
    let (_g, _) = setup_no_gio(&d.dir("unused-home-trash"));
    topdirtrash::test_set_mount_body(Some(format!(
        "28 22 259:1 /@data {} rw - btrfs /dev/nvme0n1p1 rw\n",
        vol.display()
    )));
    let own = vol.join(format!(
        ".Trash-{}",
        crate::backend::manifestdir::current_uid()
    ));

    for len in [245usize, 246, 255] {
        for kind in ["ascii", "utf8_3", "utf8_4", "invalid_utf8"] {
            let name = make_name(kind, len);
            let path = vol.join(&name);
            let payload = format!("topdir-{kind}-{len}");
            std::fs::write(&path, &payload).unwrap();

            let mut batch = topdirtrash::Batch::read();
            let mut unsynced = std::collections::BTreeSet::new();
            let entry = topdirtrash::rename_to_topdir(&mut batch, &path, &mut unsynced)
                .expect("topdir handles long name")
                .expect("topdir rename succeeds");
            assert!(!path.exists());

            let files: Vec<OsString> = std::fs::read_dir(own.join("files"))
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            assert_eq!(files.len(), 1);
            assert!(files[0].len() + ".trashinfo".len() <= NAME_MAX);
            if len <= 245 {
                assert_eq!(files[0], name);
            }
            let record = topdirtrash::resolve(&entry.uri).expect("topdir resolves shortened entry");
            assert_eq!(record.entry.original, path);

            topdirtrash::restore_from_topdir(&entry)
                .expect("topdir handles restore")
                .expect("restore brings back full name");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), payload);
            std::fs::remove_file(&path).unwrap();
        }
    }
}

#[test]
fn colliding_245_and_255_byte_names_get_unique_bounded_names_and_restore_cleanly() {
    let d = TestDir::new("longname-collide");
    let (trash_root, work) = (d.dir("xdg").join("Trash"), d.dir("work"));
    let (_g, spawns) = setup_no_gio(&trash_root);

    // Twelve 255-byte files that all shorten to the same base Trash name (covers .2..12).
    let mut paths = Vec::new();
    for i in 0..12usize {
        let name = format!("{}{i:03}.txt", "c".repeat(248));
        assert_eq!(name.len(), 255);
        let p = work.join(&name);
        std::fs::write(&p, format!("item-{i}")).unwrap();
        paths.push(p);
    }
    let (entries, failed, err) = trash::trash(&paths);
    assert_eq!(
        (entries.len(), failed, err.as_str(), *spawns.borrow()),
        (12, 0, "", 0)
    );
    let files: Vec<OsString> = std::fs::read_dir(trash_root.join("files"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(files.len(), 12);
    for f in &files {
        assert!(f.len() + ".trashinfo".len() <= NAME_MAX && f.as_bytes().ends_with(b".txt"));
    }

    // Two identical 245-byte files from two folders: first keeps exact name, second shortens for .2.
    let (sub1, sub2) = (d.dir("sub1"), d.dir("sub2"));
    let name245 = format!("{}.txt", "q".repeat(241));
    assert_eq!(name245.len(), 245);
    let (p1, p2) = (sub1.join(&name245), sub2.join(&name245));
    std::fs::write(&p1, "first").unwrap();
    std::fs::write(&p2, "second").unwrap();
    let (e1, f1, _) = trash::trash(std::slice::from_ref(&p1));
    let (e2, f2, _) = trash::trash(std::slice::from_ref(&p2));
    assert_eq!(
        (e1.len(), f1, e2.len(), f2, *spawns.borrow()),
        (1, 0, 1, 0, 0)
    );
    assert_eq!(e2[0].uri, format!("trash:///{}.2.txt", "q".repeat(239)));
    assert!(trash_root.join("files").join(&name245).is_file());
    assert!(trash_root
        .join("info")
        .join(format!("{name245}.trashinfo"))
        .is_file());

    let mut journal = Journal::new();
    journal.push(UndoEntry {
        op: "trash".into(),
        steps: entries
            .into_iter()
            .chain(e1)
            .chain(e2)
            .map(Step::Trashed)
            .collect(),
    });
    journal.undo().expect("undo restores all colliding entries");
    assert_eq!(*spawns.borrow(), 0);
    for (i, p) in paths.iter().enumerate() {
        assert_eq!(std::fs::read_to_string(p).unwrap(), format!("item-{i}"));
    }
    assert_eq!(std::fs::read_to_string(&p1).unwrap(), "first");
    assert_eq!(std::fs::read_to_string(&p2).unwrap(), "second");
}

#[test]
fn replace_copy_to_home_trash_handles_255_byte_name() {
    let d = TestDir::new("longname-replace");
    let trash_root = d.dir("xdg").join("Trash");
    let (_g, _) = setup_no_gio(&trash_root);
    let path = d.dir("src").join(OsStr::from_bytes(
        &[vec![b'r'; 251], b".txt".to_vec()].concat(),
    ));
    std::fs::write(&path, "replaced").unwrap();
    let entry = trash_to_home(&path, &AtomicBool::new(false)).expect("trash_to_home succeeds");
    assert!(!path.exists());
    let mut journal = Journal::new();
    journal.push(UndoEntry {
        op: "replace".into(),
        steps: vec![Step::Trashed(entry)],
    });
    journal
        .undo()
        .expect("undo restores replaced 255-byte file");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "replaced");
}

// gio does not find a name in the Trash again once it has restored it, so the next item with that name needs another one.
#[test]
fn a_file_replaced_again_gets_a_new_name_in_the_home_trash() {
    let d = TestDir::new("again-replace");
    let trash_root = d.dir("xdg").join("Trash");
    let (_g, _) = setup_no_gio(&trash_root);
    let path = d.dir("src").join("a.txt");
    let mut names = std::collections::BTreeSet::new();
    for _ in 0..3 {
        std::fs::write(&path, "replaced").unwrap();
        let entry = trash_to_home(&path, &AtomicBool::new(false)).expect("trash_to_home succeeds");
        assert_ne!(entry.uri, "trash:///a.txt");
        assert!(entry.uri.ends_with(".txt") && names.insert(entry.uri.clone()), "{}", entry.uri);
        let mut journal = Journal::new();
        journal.push(UndoEntry { op: "replace".into(), steps: vec![Step::Trashed(entry)] });
        journal.undo().expect("undo restores the file");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "replaced");
    }
}

// Both names are cut to the same bytes, and nothing changes between the two.
#[test]
fn two_long_names_that_are_cut_alike_get_different_names_in_the_home_trash() {
    let d = TestDir::new("alike-replace");
    let trash_root = d.dir("xdg").join("Trash");
    let (_g, _) = setup_no_gio(&trash_root);
    let src = d.dir("src");
    let [first, second] = ["A", "B"].map(|end| {
        let path = src.join(format!("{}{end}.txt", "x".repeat(227)));
        std::fs::write(&path, end).unwrap();
        let entry = trash_to_home(&path, &AtomicBool::new(false)).expect("trash_to_home succeeds");
        let uri = entry.uri.clone();
        let mut journal = Journal::new();
        journal.push(UndoEntry { op: "replace".into(), steps: vec![Step::Trashed(entry)] });
        journal.undo().expect("undo restores the file");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), end);
        uri
    });
    // A number from the clock would be close to the one before it, and the same when the clock stands still.
    let number = |uri: &str| uri.rsplit('.').nth(1).unwrap().parse::<i64>().unwrap();
    assert!((number(&first) - number(&second)).abs() > 1000, "{first} {second}");
    // The record beside the item needs ".trashinfo" more, and eCryptfs takes no name over 143 bytes.
    assert!(first.len() - "trash:///".len() + ".trashinfo".len() <= 143, "{first}");
}

// Counted names stay whole: a shorter cut gives different files the same names, and an old Undo then meets the wrong file.
#[test]
fn an_ordinary_delete_keeps_the_end_of_a_long_name_that_is_taken() {
    let d = TestDir::new("counted-whole");
    let (trash_root, work) = (d.dir("xdg").join("Trash"), d.dir("work"));
    let (_g, _) = setup_no_gio(&trash_root);
    let stem = format!("{}A", "x".repeat(140));
    let paths = ["one", "two"].map(|folder| {
        let path = d.dir(folder).join(format!("{stem}.txt"));
        std::fs::write(&path, folder).unwrap();
        path
    });
    let (entries, failed, _) = trash::trash(&paths);
    assert_eq!((entries.len(), failed), (2, 0));
    assert_eq!(entries[1].uri, format!("trash:///{stem}.2.txt"));
    // The file that owns the shorter name still gets it.
    let other = work.join(format!("{}.2.txt", "x".repeat(127)));
    std::fs::write(&other, "other").unwrap();
    let (entries, _, _) = trash::trash(std::slice::from_ref(&other));
    assert!(entries[0].uri.ends_with(&format!("/{}.2.txt", "x".repeat(127))));
}

// One name more than before is one more that another file can have, and an old Undo would then meet that file.
#[test]
fn a_counted_name_stops_below_a_thousand() {
    let d = TestDir::new("counted-end");
    let (files, info) = trash_dirs(&d.dir("Trash")).unwrap();
    let take = || reserve(Some(&files), &info, Path::new("/a.txt"), OsStr::new("a.txt"), 1, false, &|| {});
    let names: Vec<_> = std::iter::from_fn(|| take().ok()).map(|(name, _)| name).collect();
    assert_eq!((names.len(), names.last().unwrap().to_str()), (999, Some("a.999.txt")));
}
