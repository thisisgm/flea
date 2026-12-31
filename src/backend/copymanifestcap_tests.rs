//! A folder past the record caps, or one with no drive to keep its records on, can be copied, and deletion needs the creation records.
use crate::backend::collide::tests::owned;
use crate::backend::collide::Policy;
use crate::backend::copyfile::{self, test_after_publish, test_force_exdev};
use crate::backend::copymanifest::test_room;
use crate::backend::fsinfo::{test_magic, FailStatfs};
use crate::backend::opsreq::{run_transfer_listed, OpMsg, TransferChecks};
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Journal, Step};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;

// Puts the thread's test-only settings back however a test ends.
struct Room;

impl Room {
    fn hold(entries: Option<usize>) -> Self {
        test_room(entries);
        test_force_exdev(true);
        Room
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        test_room(None);
        test_force_exdev(false);
    }
}

const NO_STORE: Option<usize> = Some(0);
const PAST_THE_CAP: Option<usize> = Some(2);

fn folder(d: &TestDir) -> PathBuf {
    let source = d.dir("source/item");
    for name in ["a", "b", "c"] {
        std::fs::write(source.join(name), name).unwrap();
    }
    source
}

fn transfer(d: &TestDir, moving: bool, source: &Path) -> (usize, Entry) {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: None,
        collision: Policy::default(),
    };
    let history = d.dir("history");
    // Records are only ever saved in a folder closed to everyone else.
    std::fs::set_permissions(&history, std::fs::Permissions::from_mode(0o700)).unwrap();
    run_transfer_listed(
        1,
        moving,
        owned(&[source]),
        d.dir("dest"),
        Default::default(),
        tx,
        checks,
        Some(history),
    );
    let done = rx.iter().find_map(|msg| match msg {
        OpMsg::TransferDone { ok, entry, .. } => Some((ok, entry)),
        _ => None,
    });
    done.unwrap()
}

fn undo(entry: Entry) -> Result<String, crate::error::FleaError> {
    let mut journal = Journal::new();
    journal.push(entry);
    journal.undo()
}

fn recorded(entry: &Entry) -> bool {
    matches!(
        &entry.steps[..],
        [Step::Copied {
            manifest_nonce: Some(_),
            ..
        }]
    )
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// The kernel clock moves in ticks, so an edit counts as later only once the change time shows it.
fn edit(path: &Path, root: &Path) {
    let was = ItemIdentity::inspect(root).unwrap();
    while !ItemIdentity::inspect(path).unwrap().changed_after(&was) {
        std::fs::write(path, "edited").unwrap();
    }
}

#[test]
fn a_move_with_no_records_keeps_both_trees() {
    for entries in [NO_STORE, PAST_THE_CAP] {
        let _room = Room::hold(entries);
        let d = TestDir::new("capmove");
        let source = folder(&d);
        let (ok, entry) = transfer(&d, true, &source);
        assert_eq!((ok, source.exists()), (0, true), "room for {entries:?}");
        assert_eq!(names(&d.join("dest/item")), ["a", "b", "c"]);
        assert!(undo(entry).is_err());
        assert_eq!(names(&source), ["a", "b", "c"]);
        assert_eq!(names(&d.join("dest/item")), ["a", "b", "c"]);
    }
}

#[test]
fn a_copy_with_no_records_refuses_undo_even_before_an_edit() {
    for entries in [NO_STORE, PAST_THE_CAP] {
        let _room = Room::hold(entries);
        let d = TestDir::new("capcopy");
        let source = folder(&d);
        let landed = d.join("dest/item");
        let (ok, entry) = transfer(&d, false, &source);
        assert_eq!((ok, recorded(&entry)), (1, false), "room for {entries:?}");
        assert!(undo(entry.clone()).unwrap_err().msg.contains("could not be read"));
        assert!(landed.is_dir());
        edit(&landed.join("b"), &landed);
        let error = undo(entry).unwrap_err();
        assert!(
            error.msg.contains("could not be read"),
            "{}",
            error.msg
        );
        assert_eq!(names(&landed), ["a", "b", "c"], "one edit keeps every item");
    }
}

#[test]
fn a_folder_under_the_cap_keeps_its_records_and_needs_them_whole() {
    let _room = Room::hold(Some(4));
    let d = TestDir::new("capunder");
    let source = folder(&d);
    let landed = d.join("dest/item");
    let (_, entry) = transfer(&d, false, &source);
    assert!(recorded(&entry), "four items fit");
    assert_eq!(undo(entry).unwrap(), "copy");
    assert!(!landed.exists());
    let (_, entry) = transfer(&d, false, &source);
    let list = std::fs::read_dir(d.join("history/undo-lists"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    d.assert_contains(&list);
    let len = list.metadata().unwrap().len();
    std::fs::write(&list, vec![0xFF; len as usize]).unwrap();
    let error = undo(entry).unwrap_err();
    assert!(error.msg.contains("could not be read"), "{}", error.msg);
    assert_eq!(
        names(&landed),
        ["a", "b", "c"],
        "damaged records remove nothing"
    );
}

#[test]
fn a_move_with_no_records_refuses_even_while_the_root_is_unchanged() {
    use std::sync::atomic::AtomicBool;
    let d = TestDir::new("capverify");
    let landed = folder(&d);
    let (cancel, mut sink) = (AtomicBool::new(false), |_: u64, _: u64| {});
    let mut progress = copyfile::Progress {
        cancel: &cancel,
        on_bytes: &mut sink,
        tree: Some(0),
        partial: None,
        manifest: None,
        durability: None,
        for_move: true,
        copied_entries: 4,
    };
    // The root goes last, as a copy leaves it.
    std::fs::set_permissions(&landed, landed.metadata().unwrap().permissions()).unwrap();
    let mut published = Some(ItemIdentity::inspect(&landed).unwrap());
    copyfile::verify_copied_tree(&mut progress, &landed, &mut published).expect_err("even an unchanged root proves nothing");
    edit(&landed.join("a"), &landed);
    copyfile::verify_copied_tree(&mut progress, &landed, &mut published)
        .expect_err("the edit is newer than the root");
}

// No number of items substitutes for creation records.
#[test]
fn a_move_with_no_records_refuses_a_landing_that_lost_or_gained_an_item() {
    use std::sync::atomic::AtomicBool;
    for made in [4, 5, 3] {
        let d = TestDir::new("capcount");
        let landed = folder(&d);
        let (cancel, mut sink) = (AtomicBool::new(false), |_: u64, _: u64| {});
        let mut progress = copyfile::Progress {
            cancel: &cancel,
            on_bytes: &mut sink,
            tree: Some(0),
            partial: None,
            manifest: None,
            durability: None,
            for_move: true,
            copied_entries: made,
        };
        std::fs::set_permissions(&landed, landed.metadata().unwrap().permissions()).unwrap();
        let mut published = Some(ItemIdentity::inspect(&landed).unwrap());
        let checked = copyfile::verify_copied_tree(&mut progress, &landed, &mut published);
        assert!(checked.is_err(), "{made} made, 4 there: {checked:?}");
    }
}

#[test]
fn a_move_with_no_records_keeps_its_source_when_the_landing_cannot_be_read() {
    use std::sync::atomic::AtomicBool;
    if crate::backend::manifestdir::current_uid() == 0 {
        return;
    }
    let d = TestDir::new("capunread");
    let landed = folder(&d);
    let inner = landed.join("inner");
    std::fs::create_dir(&inner).unwrap();
    let (cancel, mut sink) = (AtomicBool::new(false), |_: u64, _: u64| {});
    let mut progress = copyfile::Progress {
        cancel: &cancel,
        on_bytes: &mut sink,
        tree: Some(0),
        partial: None,
        manifest: None,
        durability: None,
        for_move: true,
        copied_entries: 5,
    };
    let mode = |path: &Path, bits: u32| std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).unwrap();
    for bits in [0o700, 0o000] {
        mode(&inner, bits);
        mode(&landed, 0o700);
        let mut published = Some(ItemIdentity::inspect(&landed).unwrap());
        let checked = copyfile::verify_copied_tree(&mut progress, &landed, &mut published);
        mode(&inner, 0o700);
        assert!(checked.is_err(), "{checked:?}");
    }
}

// Lets the clock pass the settled root, as a busy machine does between the folder's last change and the next look at it.
fn wait_past(root: &Path) {
    let was = ItemIdentity::inspect(root).unwrap();
    let probe = root.parent().unwrap().join("clock");
    while std::fs::write(&probe, "tick").is_ok() && !ItemIdentity::inspect(&probe).unwrap().changed_after(&was) {}
    std::fs::remove_file(&probe).unwrap();
}

// Another program's file takes a child's place, and the root ends no older than it. `hide` puts the root's date back.
fn replace(root: &Path, child: &str, hide: bool) {
    let date = root.metadata().unwrap().modified().unwrap();
    wait_past(root);
    let (child, theirs) = (root.join(child), root.parent().unwrap().join("theirs"));
    let newer = || ItemIdentity::inspect(&child).unwrap().changed_after(&ItemIdentity::inspect(root).unwrap());
    loop {
        std::fs::write(&theirs, "theirs").unwrap();
        std::fs::rename(&theirs, &child).unwrap();
        if hide {
            std::fs::File::open(root).unwrap().set_modified(date).unwrap();
        }
        if !newer() {
            return;
        }
    }
}

#[test]
fn a_child_replaced_as_its_folder_is_published_stays_with_no_records() {
    for entries in [NO_STORE, PAST_THE_CAP] {
        for (child, hide) in [("b", false), ("b", true), ("inner/d", true)] {
            for moving in [true, false] {
                let what = format!("room for {entries:?}, {child}, hidden {hide}, moving {moving}");
                let _room = Room::hold(entries);
                let d = TestDir::new("caplate");
                let source = folder(&d);
                std::fs::create_dir(source.join("inner")).unwrap();
                std::fs::write(source.join("inner/d"), "d").unwrap();
                let landed = d.join("dest/item");
                let at = landed.clone();
                test_after_publish(move || replace(&at, child, hide));
                let (ok, entry) = transfer(&d, moving, &source);
                assert_eq!(ok, usize::from(!moving), "{what}");
                if !entry.steps.is_empty() {
                    undo(entry).expect_err(&what);
                }
                assert_eq!(std::fs::read_to_string(landed.join(child)).unwrap(), "theirs", "{what}");
                assert_eq!(names(&landed), ["a", "b", "c", "inner"], "{what}");
                assert_eq!(names(&source), ["a", "b", "c", "inner"], "{what}");
            }
        }
    }
}

#[test]
fn a_late_publication_does_not_supply_missing_creation_records() {
    for entries in [NO_STORE, PAST_THE_CAP] {
        for moving in [true, false] {
            let _room = Room::hold(entries);
            let d = TestDir::new("caplatequiet");
            let source = folder(&d);
            // One of each kind, so the count of items made has to match the walk's, below the levels held open as well.
            std::fs::create_dir_all(source.join("deep").join(["d"; 20].join("/"))).unwrap();
            std::fs::write(source.join("deep/d/file"), "deep").unwrap();
            std::fs::create_dir(source.join("empty")).unwrap();
            std::os::unix::fs::symlink("a", source.join("link")).unwrap();
            std::os::unix::fs::symlink("nowhere", source.join("broken")).unwrap();
            crate::backend::fifotest::mkfifo(&source.join("pipe"));
            let landed = d.join("dest/item");
            let at = landed.clone();
            // The same change a rename in a later tick leaves: a new change time and nothing else.
            test_after_publish(move || {
                wait_past(&at);
                std::fs::set_permissions(&at, at.metadata().unwrap().permissions()).unwrap();
            });
            let (ok, entry) = transfer(&d, moving, &source);
            assert_eq!((ok, source.exists()), (usize::from(!moving), true), "room for {entries:?}");
            assert!(undo(entry).is_err());
            assert_eq!((names(&source).len(), names(&landed).len()), (8, 8));
        }
    }
}

// Puts the thread's own drives back however a test ends and serializes simulated FUSE/SMB worker slots.
struct Drive {
    _workers: std::sync::MutexGuard<'static, ()>,
}

impl Drive {
    fn fake(magic: i64) -> Self {
        let _workers = crate::backend::copyread::test_workers();
        test_magic(Some(magic));
        Drive { _workers }
    }
}

impl Drop for Drive {
    fn drop(&mut self) {
        test_magic(None);
    }
}

#[test]
fn a_folder_on_a_drive_whose_change_times_prove_nothing_needs_its_records() {
    // FUSE, then SMB as the kernel's cifs answers.
    for magic in [0x6573_5546, 0xFF53_4D42] {
        for (entries, moving) in [NO_STORE, PAST_THE_CAP, None].into_iter().flat_map(|room| [(room, true), (room, false)]) {
            let _room = Room::hold(entries);
            let _drive = Drive::fake(magic);
            let d = TestDir::new("capdrive");
            let source = folder(&d);
            let (ok, entry) = transfer(&d, moving, &source);
            let (what, whole) = (format!("room for {entries:?} on {magic:#x}, moving {moving}"), entries.is_none());
            assert_eq!((ok, source.exists()), (usize::from(whole || !moving), !(whole && moving)), "{what}");
            assert_eq!(names(&d.join("dest/item")), ["a", "b", "c"], "{what}");
            let undone = undo(entry);
            assert_eq!((undone.is_ok(), d.join("dest/item").exists()), (whole, !whole), "{what}: {undone:?}");
            assert_eq!(names(&source), ["a", "b", "c"], "{what}");
        }
    }
}

#[test]
fn a_landed_folder_on_an_unknown_drive_is_refused_without_records() {
    use std::sync::atomic::AtomicBool;
    let d = TestDir::new("capunknown");
    let landed = folder(&d);
    let (cancel, mut sink) = (AtomicBool::new(false), |_: u64, _: u64| {});
    let mut progress = copyfile::Progress {
        cancel: &cancel,
        on_bytes: &mut sink,
        tree: Some(0),
        partial: None,
        manifest: None,
        durability: None,
        for_move: true,
        copied_entries: 4,
    };
    let mut published = Some(ItemIdentity::inspect(&landed).unwrap());
    let _unread = FailStatfs::on();
    let refused = copyfile::verify_copied_tree(&mut progress, &landed, &mut published).unwrap_err();
    assert_eq!(refused.msg, "the record of this copied folder could not be read; both kept");
}
