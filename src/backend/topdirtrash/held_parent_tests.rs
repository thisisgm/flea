// Another user of a share swaps a folder below the held one for a link while a transfer replaces files in it.
use super::super::sshfs_restore::SYMLINK_REFUSED;
use super::*;
use crate::backend::collide::STILL_IN_TRASH;
use crate::backend::mergeapply::{replacing_deferred, Deferred};
use crate::backend::testdir::TestDir;
use crate::backend::trash;
use crate::backend::undo::Step;
use crate::error::FleaError;
use std::os::unix::fs::symlink;

const LARGE: u64 = 16 * 1024 * 1024;

struct Share {
    root: TestDir,
    top: PathBuf,
}

impl Share {
    fn new(name: &str) -> Share {
        let root = TestDir::new(name);
        let top = root.dir("mnt").canonicalize().unwrap();
        ["mnt/dest/a/b", "mnt/other/b"].iter().for_each(|dir| drop(root.dir(dir)));
        crate::backend::hometrash::set_test_trash_root(None);
        super::super::test_set_mount_body(Some(format!("1 0 0:99 / {} rw - nfs4 srv:/vol rw\n", top.display())));
        super::super::test_set_mount_options(Some(Default::default()));
        Share { root, top }
    }

    // An old file large enough for the Trash of the share.
    fn old(&self, at: &str) -> PathBuf {
        let path = self.root.file(at, "old bytes");
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(LARGE).unwrap();
        path
    }

    fn trashed(&self) -> usize {
        let files = self.top.join(format!(".Trash-{}/files", crate::backend::manifestdir::current_uid()));
        std::fs::read_dir(files).map_or(0, Iterator::count)
    }

    // dest/a becomes a link to a folder of the same shape.
    fn swap(&self) {
        std::fs::rename(self.top.join("dest/a"), self.top.join("dest/aside")).unwrap();
        symlink("../other", self.top.join("dest/a")).unwrap();
    }

    fn swap_back(&self) {
        std::fs::remove_file(self.top.join("dest/a")).unwrap();
        std::fs::rename(self.top.join("dest/aside"), self.top.join("dest/a")).unwrap();
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        super::super::test_set_mount_body(None);
        super::super::test_set_mount_options(None);
    }
}

fn cancelled() -> FleaError {
    FleaError { where_: "transfer".into(), path: String::new(), msg: CANCELLED.into() }
}

#[test]
fn a_swapped_folder_below_the_held_one_never_takes_the_old_file() {
    let share = Share::new("held-parent-undo");
    let old = share.old("mnt/dest/a/b/old.bin");
    let held = destdir::DestDir::recorded(&share.top.join("dest")).unwrap();
    let item = held.at().join("a/b/old.bin");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());
    let error = replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        share.swap();
        Err(cancelled())
    })
    .unwrap_err();
    assert_eq!(error.msg, format!("{CANCELLED}{STILL_IN_TRASH} ({SYMLINK_REFUSED})"));
    assert_eq!(std::fs::read_dir(share.top.join("other/b")).unwrap().count(), 0);
    assert_eq!(share.trashed(), 1);
    let [Step::Trashed(entry)] = steps.as_slice() else { panic!("the old file keeps its step") };
    let mut shown = entry.clone();
    shown.original = old.clone();
    for entry in [entry, &shown] {
        assert_eq!(trash::restore(entry).unwrap_err().msg, SYMLINK_REFUSED);
        assert_eq!(share.trashed(), 1);
    }
    share.swap_back();
    trash::restore(&shown).unwrap();
    assert_eq!((old.metadata().unwrap().len(), share.trashed()), (LARGE, 0));
}

#[test]
fn a_nested_old_file_returns_below_the_held_folder() {
    let share = Share::new("held-parent-back");
    share.old("mnt/dest/a/b/old.bin");
    let held = destdir::DestDir::recorded(&share.top.join("dest")).unwrap();
    let item = held.at().join("a/b/old.bin");
    let (mut steps, mut deferred) = (Vec::new(), Deferred::begin());
    let error = replacing_deferred(&item, &mut steps, &mut deferred, &AtomicBool::new(false), |_| {
        std::fs::rename(share.top.join("dest"), share.top.join("renamed")).unwrap();
        std::fs::create_dir_all(share.top.join("dest/a/b")).unwrap();
        Err(cancelled())
    })
    .unwrap_err();
    assert_eq!((error.msg.as_str(), steps.len(), share.trashed()), (CANCELLED, 0, 0));
    assert_eq!(share.top.join("renamed/a/b/old.bin").metadata().unwrap().len(), LARGE);
    assert_eq!(std::fs::read_dir(share.top.join("dest/a/b")).unwrap().count(), 0);
}

// The first file has the folder checked and remembered; the swap comes before the second.
#[test]
fn replace_takes_no_file_through_a_swapped_folder() {
    let share = Share::new("held-parent-replace");
    share.old("mnt/dest/a/b/first.bin");
    share.old("mnt/dest/a/b/second.bin");
    let theirs = share.old("mnt/other/b/second.bin");
    let held = destdir::DestDir::recorded(&share.top.join("dest")).unwrap();
    let (mut batch, cancel) = (Batch::default(), AtomicBool::new(false));
    let mut replace = |name: &str| rename(&mut batch, &held.at().join("a/b").join(name), share.top.clone(), &cancel).unwrap();
    replace("first.bin").unwrap();
    share.swap();
    assert_eq!(replace("second.bin").unwrap_err(), TRASH_REFUSED);
    assert!(theirs.exists());
    assert_eq!(share.trashed(), 1);
    share.swap_back();
    replace("second.bin").unwrap();
    assert_eq!(share.trashed(), 2);
}

// The held folder is above the mount, so the item is walked from the top of the mount.
#[test]
fn a_mount_below_the_held_folder_gives_its_file_back() {
    let share = Share::new("held-parent-mount");
    let old = share.old("mnt/dest/old.bin");
    let held = destdir::DestDir::recorded(share.top.parent().unwrap()).unwrap();
    let item = held.at().join("mnt/dest/old.bin");
    let mut batch = Batch::default();
    let entry = rename(&mut batch, &item, share.top.clone(), &AtomicBool::new(false)).unwrap().unwrap();
    assert!(!old.exists());
    trash::restore(&entry).unwrap();
    assert_eq!((old.metadata().unwrap().len(), share.trashed()), (LARGE, 0));
}
