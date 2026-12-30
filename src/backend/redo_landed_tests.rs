// What a redo journals when the item at its destination is not, or not only, what the redo put there.
use super::*;
use crate::backend::copyfile::{copy_any, test_before_folder_open, test_cancel_after_write, test_fail_settled, test_force_exdev, Progress};
use crate::backend::copystage::test_in_place;
use crate::backend::durable::Durability;
use crate::backend::testdir::TestDir;
use crate::backend::undo::Journal;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::mpsc::channel;

// Two folders of one drive count as two drives, until the test ends.
struct Drives;

impl Drives {
    fn apart() -> Self {
        test_force_exdev(true);
        Self
    }
}

impl Drop for Drives {
    fn drop(&mut self) {
        test_force_exdev(false);
        test_in_place(false);
        test_cancel_after_write(false);
    }
}

// A transferred item that Undo took back, so the next redo puts it at the destination again.
fn undone(moving: bool, source: &Path, landed: &Path) -> Journal {
    let mut journal = Journal::new();
    journal.push(if moving { rename(source, landed) } else { copy(source, landed) });
    journal.undo().unwrap();
    assert!(source.exists() && !landed.exists());
    journal
}

fn rename(source: &Path, landed: &Path) -> Entry {
    let input = ItemIdentity::inspect(source).unwrap();
    fs::rename(source, landed).unwrap();
    Entry { op: "move".into(), steps: vec![undo::moved(source, landed, input).unwrap()] }
}

// The copy the app makes, journaled by the identity it published. A folder is older than its files in a copy made by hand.
fn copy(source: &Path, landed: &Path) -> Entry {
    let (input, cancel) = (ItemIdentity::inspect(source).unwrap(), AtomicBool::new(false));
    let mut durability = Durability::begin(landed.parent().unwrap());
    let mut p = Progress { cancel: &cancel, on_bytes: &mut |_, _| {}, partial: None, tree: None, manifest: None, durability: Some(&mut durability), for_move: false, copied_entries: 0 };
    copy_any(source, landed, &mut p).unwrap();
    let made = crate::backend::copymanifest::finish_complete(p.manifest.take(), landed, p.copied_entries);
    let created = durability.landed.take().unwrap();
    let mut step = undo::copied_as(source, landed, input, created);
    if let Step::Copied { manifest, .. } = &mut step { *manifest = made; }
    Entry { op: "copy".into(), steps: vec![step] }
}

fn redo(journal: &mut Journal) -> Result<String, FleaError> {
    journal.redo(1, &AtomicBool::new(false), &channel().0)
}

// Another program takes the item's name in the moment after the redo's rename.
fn replaced_after_rename(landed: &Path, aside: PathBuf, folder: bool) -> preflight::HookGuard {
    let at = landed.to_path_buf();
    preflight::on_after_rename(move |_| {
        fs::rename(&at, &aside).unwrap();
        if folder { fs::create_dir(&at).unwrap(); }
        fs::write(if folder { at.join("theirs") } else { at.clone() }, "theirs").unwrap();
    })
}

// Another program takes the item's name as soon as the redo has landed it.
#[test]
fn undo_keeps_what_replaced_a_redone_item() {
    for (moving, folder) in [(false, false), (false, true), (true, false), (true, true)] {
        let d = TestDir::new("redolanded");
        let (source, landed, aside) = (d.join("item"), d.dir("dest").join("item"), d.join("aside"));
        let theirs = if folder { landed.join("theirs") } else { landed.clone() };
        if folder {
            fs::create_dir(&source).unwrap();
            fs::write(source.join("a"), "ours").unwrap();
        } else {
            fs::write(&source, "ours").unwrap();
        }
        let mut journal = undone(moving, &source, &landed);
        let _drives = Drives::apart();
        let (at, file) = (landed.clone(), theirs.clone());
        let hook = preflight::on_after_rename(move |_| {
            fs::rename(&at, &aside).unwrap();
            if folder { fs::create_dir(&at).unwrap(); }
            fs::write(&file, "theirs").unwrap();
        });
        journal.redo(1, &AtomicBool::new(false), &channel().0).unwrap();
        drop(hook);
        let refused = journal.undo();
        assert_eq!(fs::read_to_string(&theirs).ok().as_deref(), Some("theirs"), "moving {moving}, folder {folder}");
        assert!(refused.is_err(), "moving {moving}, folder {folder}");
    }
}

// The last look at the redone folder fails, so nothing tells it from the file or folder that took its name.
#[test]
fn undo_keeps_what_replaced_a_redone_folder_that_was_not_read() {
    for folder in [false, true] {
        let d = TestDir::new("redounread");
        let (source, landed) = (d.dir("item"), d.dir("dest").join("item"));
        fs::write(source.join("a"), "ours").unwrap();
        let mut journal = undone(false, &source, &landed);
        test_fail_settled();
        let hook = replaced_after_rename(&landed, d.join("aside"), folder);
        let redone = redo(&mut journal);
        drop(hook);
        let refused = journal.undo();
        let theirs = if folder { landed.join("theirs") } else { landed };
        assert_eq!(fs::read_to_string(theirs).ok().as_deref(), Some("theirs"), "folder {folder}");
        assert!(redone.unwrap_err().msg.contains("undo cannot take this copy back") && refused.is_err());
    }
}

// A move on one drive is a plain rename, in its own folder or to another one.
#[test]
fn undo_keeps_what_replaced_a_redone_rename() {
    for (name, folder) in [("renamed", false), ("renamed", true), ("dest/item", false), ("dest/item", true)] {
        let d = TestDir::new("redorenamed");
        d.dir("dest");
        let (source, landed, aside) = (d.join("item"), d.join(name), d.join("aside"));
        if folder { fs::create_dir(&source).unwrap() } else { fs::write(&source, "ours").unwrap() }
        let mut journal = undone(true, &source, &landed);
        let hook = replaced_after_rename(&landed, aside.clone(), folder);
        redo(&mut journal).unwrap();
        drop(hook);
        let refused = journal.undo();
        assert!(!source.exists() && landed.exists() && aside.exists(), "{name}, folder {folder}");
        assert!(refused.unwrap_err().msg.contains("replaced"), "{name}, folder {folder}");
    }
}

// The older copy step must not take the other program's file for the copy it made, or the second Undo deletes that file.
#[test]
fn undo_of_the_copy_below_a_redone_rename_keeps_what_replaced_it() {
    let d = TestDir::new("redochain");
    let (source, copied, landed) = (d.file("item", "ours"), d.join("copied"), d.dir("dest").join("copied"));
    let (mut first, moved) = (copy(&source, &copied), rename(&copied, &landed));
    // The move gave the copy a new change time, and the history follows it.
    let Step::Moved { before, after, .. } = &moved.steps[0] else { panic!("a move") };
    first.rebase(before, after);
    let mut journal = Journal::new();
    journal.push(first);
    journal.push(moved);
    journal.undo().unwrap();
    let hook = replaced_after_rename(&landed, d.join("aside"), false);
    redo(&mut journal).unwrap();
    drop(hook);
    let replies = [journal.undo().is_err(), journal.undo().is_err()];
    assert_eq!(fs::read_to_string(&landed).ok().as_deref(), Some("theirs"), "{replies:?}");
    assert!(source.exists() && !copied.exists() && replies[0]);
}

// Another file of the same length and date takes the name.
fn replace_alike(at: &Path, aside: &Path) {
    let date = at.metadata().unwrap().modified().unwrap();
    fs::rename(at, aside).unwrap();
    fs::write(at, "new!").unwrap();
    fs::File::options().write(true).open(at).unwrap().set_modified(date).unwrap();
}

// The other program's file has the renamed one's length and date, and the drive numbers it as it likes. That is enough to put it
// back under the old name, and no proof for the copy step below, which would delete it.
#[test]
fn undo_of_the_copy_below_a_redone_rename_keeps_a_lookalike() {
    use crate::backend::{iomount, mountinfo::dev_majmin};
    use std::os::unix::fs::MetadataExt;
    for drive in ["fuse.sshfs", "fuse.other", "ext4"] {
        let d = TestDir::new("redolookalike");
        let _mount = iomount::test_hold_body(format!(
            "1 0 0:0 / / rw - ext4 /dev/a rw\n2 1 {} / {} rw - {drive} me@nas:/ rw\n",
            dev_majmin(d.path().metadata().unwrap().dev()), d.path().display()));
        let (source, copied, landed) = (d.file("item", "ours"), d.join("copied"), d.dir("dest").join("copied"));
        let (mut first, moved) = (copy(&source, &copied), rename(&copied, &landed));
        let Step::Moved { before, after, .. } = &moved.steps[0] else { panic!("a move") };
        first.rebase(before, after);
        let mut journal = Journal::new();
        journal.push(first);
        journal.push(moved);
        journal.undo().unwrap();
        let (at, aside) = (landed.clone(), d.join("aside"));
        let hook = preflight::on_after_rename(move |_| replace_alike(&at, &aside));
        redo(&mut journal).unwrap();
        drop(hook);
        let replies = [journal.undo().map_err(|e| e.msg), journal.undo().map_err(|e| e.msg)];
        let theirs = [&landed, &copied].into_iter().find_map(|at| fs::read_to_string(at).ok());
        assert_eq!(theirs.as_deref(), Some("new!"), "{drive}: {replies:?}");
        assert!(source.exists() && replies[1].is_err(), "{drive}: {replies:?}");
    }
}

// The same when Undo is what puts the item back and the other program takes the old name then.
#[test]
fn undo_of_the_copy_below_an_undone_rename_keeps_a_lookalike() {
    let d = TestDir::new("undolookalike");
    let (source, copied, landed) = (d.file("item", "ours"), d.join("copied"), d.dir("dest").join("copied"));
    let (mut first, moved) = (copy(&source, &copied), rename(&copied, &landed));
    let Step::Moved { before, after, .. } = &moved.steps[0] else { panic!("a move") };
    first.rebase(before, after);
    let mut journal = Journal::new();
    journal.push(first);
    journal.push(moved);
    let (at, aside) = (copied.clone(), d.join("aside"));
    let hook = preflight::on_after_rename(move |_| replace_alike(&at, &aside));
    journal.undo().unwrap();
    drop(hook);
    let refused = journal.undo();
    assert_eq!(fs::read_to_string(&copied).ok().as_deref(), Some("new!"), "{refused:?}");
    assert!(source.exists() && refused.is_err());
}

// The copy goes in place and is cancelled, and the folder around it does not give it up. Its first items are gone by then.
#[test]
fn undo_takes_back_a_cancelled_redo_that_would_not_go() {
    for moving in [false, true] {
        let d = TestDir::new("redokept");
        let (source, dest) = (d.dir("item"), d.dir("dest"));
        let landed = dest.join("item");
        fs::write(source.join("a"), "ours").unwrap();
        fs::write(source.join("b"), "ours").unwrap();
        let mut journal = undone(moving, &source, &landed);
        let _drives = Drives::apart();
        test_in_place(true);
        test_cancel_after_write(true);
        let closed = dest.clone();
        test_before_folder_open(move |_| fs::set_permissions(closed, fs::Permissions::from_mode(0o500)).unwrap());
        let error = journal.redo(1, &AtomicBool::new(false), &channel().0).unwrap_err();
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(landed.is_dir(), "the folder around the copy kept it");
        journal.undo().unwrap_or_else(|e| panic!("moving {moving}: {}; {}", error.msg, e.msg));
        assert_eq!((source.join("a").exists(), source.join("b").exists(), landed.exists()), (true, true, false));
    }
}

// The item crosses to another drive and Undo copies it back. Another link of the same length and date takes the old name then,
// and only what the copy published tells the two apart.
#[test]
fn undo_of_the_copy_below_an_undone_move_between_drives_keeps_a_lookalike() {
    use std::os::unix::fs::{symlink, MetadataExt};
    let d = TestDir::new("undodrives");
    for replaced in [false, true] {
        let other = TestDir::new_in("undodrives", second_drive(&d));
        let (source, copied, landed) = (d.join("item"), d.join("copied"), other.join("copied"));
        let _ = fs::remove_file(&source);
        symlink("ours", &source).unwrap();
        let mut first = copy(&source, &copied);
        let input = ItemIdentity::inspect(&copied).unwrap();
        crate::backend::renamecompat::copy_then_remove(&copied, &landed).unwrap();
        let moved = Entry { op: "move".into(), steps: vec![undo::moved(&copied, &landed, input).unwrap()] };
        let Step::Moved { before, after, .. } = &moved.steps[0] else { panic!("a move") };
        first.rebase(before, after);
        let mut journal = Journal::new();
        journal.push(first);
        journal.push(moved);
        let (at, aside) = (copied.clone(), d.join("aside"));
        let hook = preflight::on_after_rename(move |_| {
            if replaced {
                let meta = at.symlink_metadata().unwrap();
                fs::rename(&at, &aside).unwrap();
                symlink("new!", &at).unwrap();
                date_link(&at, (meta.mtime(), meta.mtime_nsec()));
            }
        });
        journal.undo().unwrap();
        drop(hook);
        let second = journal.undo();
        let left = fs::read_link(&copied).ok();
        assert_eq!(left.as_deref(), replaced.then_some(Path::new("new!")), "{second:?}");
        assert!(source.is_symlink() && second.is_err() == replaced, "replaced {replaced}: {second:?}");
    }
}

// Undo has looked at the moved link on the other drive, and another program's file or link takes its name there before the copy
// back reads it. That item is not the moved one, so it stays, and the Undo of the older copy has nothing to remove.
#[test]
fn undo_of_a_move_between_drives_keeps_what_replaced_the_moved_link() {
    use crate::backend::renamecompat::{copy_then_remove, test_before_copy};
    use std::os::unix::fs::{symlink, MetadataExt};
    let d = TestDir::new("undoswapped");
    for file in [true, false] {
        let other = TestDir::new_in("undoswapped", second_drive(&d));
        let (source, copied, landed) = (d.join("item"), d.join("copied"), other.join("copied"));
        let _ = (fs::remove_file(&source), fs::remove_file(&copied));
        symlink("ours", &source).unwrap();
        let mut first = copy(&source, &copied);
        let input = ItemIdentity::inspect(&copied).unwrap();
        copy_then_remove(&copied, &landed).unwrap();
        let moved = Entry { op: "move".into(), steps: vec![undo::moved(&copied, &landed, input).unwrap()] };
        let Step::Moved { before, after, .. } = &moved.steps[0] else { panic!("a move") };
        first.rebase(before, after);
        let mut journal = Journal::new();
        journal.push(first);
        journal.push(moved);
        let (at, aside) = (landed.clone(), other.join("aside"));
        test_before_copy(move || {
            let meta = at.symlink_metadata().unwrap();
            fs::rename(&at, &aside).unwrap();
            if file {
                fs::write(&at, "new!").unwrap();
            } else {
                symlink("new!", &at).unwrap();
                date_link(&at, (meta.mtime(), meta.mtime_nsec()));
            }
        });
        let replies = [journal.undo().map_err(|e| e.msg), journal.undo().map_err(|e| e.msg)];
        let theirs = if file { fs::read_to_string(&landed).ok() } else { fs::read_link(&landed).ok().map(|to| to.display().to_string()) };
        assert_eq!(theirs.as_deref(), Some("new!"), "file {file}: {replies:?}");
        assert!(replies.iter().all(Result::is_err) && copied.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound), "file {file}: {replies:?}");
        assert!(replies[0].as_ref().unwrap_err().contains("replaced"), "file {file}: {replies:?}");
    }
}

fn second_drive(d: &TestDir) -> &'static Path {
    use std::os::unix::fs::MetadataExt;
    let here = d.path().metadata().unwrap().dev();
    ["/dev/shm", "/var/tmp", "/tmp"].map(Path::new).into_iter()
        .find(|root| root.metadata().is_ok_and(|meta| meta.dev() != here)).expect("a second drive")
}

fn date_link(at: &Path, (seconds, nanos): (i64, i64)) {
    let path = std::ffi::CString::new(at.as_os_str().as_encoded_bytes()).unwrap();
    let time = libc::timespec { tv_sec: seconds, tv_nsec: nanos };
    // SAFETY: the path is a live NUL-terminated string and the call reads exactly the two times of the array.
    let set = unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), [time; 2].as_ptr(), libc::AT_SYMLINK_NOFOLLOW) };
    assert_eq!(set, 0);
}

#[test]
fn cross_device_undo_on_sshfs_refuses_a_same_size_same_date_swap() {
    use crate::backend::iomount::test_hold_body;
    use crate::backend::mountinfo::dev_majmin;
    use crate::backend::renamecompat::test_before_copy;
    use std::os::unix::fs::{MetadataExt, symlink};
    for file in [false, true] {
        let d = TestDir::new("sshfs-undo-swap");
        let other = TestDir::new_in("sshfs-undo-swap", second_drive(&d));
        let (source, copied, moved) = (d.join("item"), d.join("copy"), other.join("copy"));
        if file { fs::write(&source, "ours").unwrap(); } else { symlink("ours", &source).unwrap(); }
        let first = copy(&source, &copied);
        let before = ItemIdentity::inspect(&copied).unwrap();
        crate::backend::renamecompat::copy_then_remove(&copied, &moved).unwrap();
        let mut journal = Journal::new();
        journal.push(first);
        journal.push(Entry { op: "move".into(), steps: vec![undo::moved(&copied, &moved, before).unwrap()] });
        let body = crate::backend::iomount::mount_body();
        let dev = dev_majmin(moved.symlink_metadata().unwrap().dev());
        let _mount = test_hold_body(format!("99 1 {dev} / {} rw - fuse.sshfs nas:/srv rw\n{body}", other.path().display()));
        let (at, saved) = (moved.clone(), other.join("aside"));
        test_before_copy(move || {
            let meta = at.symlink_metadata().unwrap();
            fs::rename(&at, &saved).unwrap();
            if file {
                fs::write(&at, "new!").unwrap();
                fs::File::options().write(true).open(&at).unwrap().set_modified(meta.modified().unwrap()).unwrap();
            } else {
                symlink("new!", &at).unwrap();
                date_link(&at, (meta.mtime(), meta.mtime_nsec()));
            }
        });
        let first = journal.undo();
        let second = journal.undo();
        let theirs = if file { fs::read_to_string(&moved).ok() } else { fs::read_link(&moved).ok().map(|to| to.display().to_string()) };
        assert_eq!(theirs.as_deref(), Some("new!"), "file {file}: {first:?}, {second:?}");
        assert!(first.is_err() && second.is_err());
        assert!(copied.symlink_metadata().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound));
    }
}

#[test]
fn raw_folder_undo_names_a_staged_file_after_a_failed_lookup() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TestDir::new("undo-raw-landed");
    let folder = dir.path().join(std::ffi::OsStr::from_bytes(b"raw-\xff"));
    fs::create_dir(&folder).unwrap();
    let staged = folder.join(".flea-bulk-7-0-1");
    let (a, b) = (folder.join("a"), folder.join("b"));
    fs::write(&a, "ours").unwrap();
    let mut steps = rename(&a, &staged).steps;
    steps.extend(rename(&staged, &b).steps);
    let mut journal = Journal::new();
    journal.push(Entry { op: "bulkrename".into(), steps });
    let saved = dir.join("saved");
    let (at, aside) = (staged.clone(), saved.clone());
    let _hook = preflight::on_after_rename(move |_| fs::rename(&at, &aside).unwrap());
    let error = journal.undo().unwrap_err();
    assert_eq!(fs::read_to_string(saved).unwrap(), "ours");
    assert!(error.msg.contains("files may remain under hidden names:"), "{error:?}");
    assert!(error.msg.ends_with(&crate::error::path_in_message(&staged)));
    assert_eq!(error.path, flea::bytename::path_text(&staged));
}
