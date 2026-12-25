// Which folder is lent to, which bits change, and what a tree with nothing locked pays.
use super::*;

pub(super) fn folder(path: &Path, quarantine: &Path) -> Option<Folder> {
    let reviewed = identity(path).unwrap();
    let (dir, quarantine) = (open_dir(path).unwrap(), open_dir(quarantine).unwrap());
    Folder::reviewed(dir, &reviewed, 0, &quarantine)
}

#[test]
fn only_the_owner_write_bit_is_lent_and_only_to_the_reviewed_mode() {
    let d = TestDir::new("lend-bits");
    let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
    set(&path, 0o550);
    let mut lent = folder(&path, &quarantine).unwrap();
    assert!(lent.lend());
    assert_eq!(mode(&path), 0o750);
    assert!(!empty(&quarantine), "a lent folder has its marker");
    lent.give_back();
    assert_eq!(mode(&path), 0o550);
    assert!(empty(&quarantine), "the marker goes with the bit");
    assert!(lent.lend());
    set(&path, 0o711);
    drop(lent);
    assert_eq!(mode(&path), 0o711, "a mode changed meanwhile stays");
    assert!(empty(&quarantine));
    set(&path, 0o550);
    let mut lent = folder(&path, &quarantine).unwrap();
    set(&path, 0o500);
    assert!(!lent.lend());
    assert_eq!(mode(&path), 0o500, "an unreviewed mode is not lent to");
    assert!(empty(&quarantine));
}

// The marker's sync can take as long as the disk does, and a chmod in that time is somebody else's.
#[test]
fn a_mode_changed_while_the_marker_is_synced_is_not_lent_to() {
    // 0755 is also the lent mode, so it must not be mistaken for the lent bit and taken back.
    for changed in [0o500, 0o755] {
        let d = TestDir::new("lend-sync-gap");
        let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
        set(&path, READ_ONLY);
        let mut locked = folder(&path, &quarantine).unwrap();
        let (target, marked) = (path.clone(), quarantine.clone());
        while_marker_syncs(move || {
            assert!(!empty(&marked), "the marker is not there yet");
            set(&target, changed);
        });
        assert!(!locked.lend(), "{changed:o}");
        assert!(IN_SYNC.with(|value| value.borrow().is_none()));
        assert_eq!(mode(&path), changed);
        assert!(empty(&quarantine), "a refused lend keeps no marker");
        drop(locked);
        assert_eq!(mode(&path), changed);
    }
}

#[test]
fn a_setgid_folder_given_to_another_group_while_its_marker_is_synced_is_not_lent_to() {
    let d = TestDir::new("lend-sync-group");
    let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
    set(&path, 0o2555);
    let mut locked = folder(&path, &quarantine).unwrap();
    while_marker_syncs(|| OUTSIDE.with(|value| value.set(true)));
    let before = touched(&path);
    let lent = locked.lend();
    OUTSIDE.with(|value| value.set(false));
    assert!(!lent);
    assert_eq!(touched(&path), before);
    assert!(empty(&quarantine));
}

#[test]
fn a_folder_whose_marker_cannot_be_written_is_not_lent_to() {
    let d = TestDir::new("lend-unmarked");
    let (path, quarantine) = (d.dir("folder"), d.dir("quarantine"));
    set(&path, READ_ONLY);
    let mut locked = folder(&path, &quarantine).unwrap();
    set(&quarantine, READ_ONLY);
    let before = touched(&path);
    assert!(!locked.lend());
    assert_eq!(touched(&path), before);
}

#[test]
fn a_replacement_at_the_reviewed_name_is_never_lent_to() {
    let d = TestDir::new("lend-replaced");
    let (parent, stage) = (
        open_dir(d.path()).unwrap(),
        open_dir(&d.dir("stage")).unwrap(),
    );
    let (path, kept) = (d.dir("folder"), d.join("kept"));
    set(&path, READ_ONLY);
    let reviewed = identity(&path).unwrap();
    set(&path, WRITABLE);
    std::fs::rename(&path, &kept).unwrap();
    set(&kept, READ_ONLY);
    d.dir("folder");
    set(&path, READ_ONLY);
    let before = touched(&path);
    let (name, new) = (OsStr::new("folder"), OsStr::new("payload"));
    let mut locked = Locked::item(&parent, name, &reviewed, 0, &stage);
    assert_eq!(
        locked.rename(&parent, name, &stage, new).unwrap_err(),
        "permission denied"
    );
    assert_eq!(touched(&path), before);
    std::fs::remove_dir(&path).unwrap();
    std::os::unix::fs::symlink(&kept, &path).unwrap();
    assert!(
        Locked::item(&parent, name, &reviewed, 0, &stage)
            .item
            .is_none(),
        "a link is not followed, even to the reviewed folder"
    );
}

#[test]
fn a_cancelled_delete_returns_setuid_setgid_and_sticky_bits() {
    for bits in [0o1555, 0o2555, 0o3555, 0o4555, 0o7555] {
        let d = TestDir::new("lend-special");
        let root = item(&d, &["sub/a", "sub/b"]);
        for path in [root.join("sub"), root.clone()] {
            set(&path, bits);
            assert_eq!(mode(&path), bits, "the fixture did not keep its bits");
        }
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let cancel = Cancellation::operation(flag.clone());
        prepare(&d)
            .unwrap()
            .delete_cancellable(&d.join("recovery"), &cancel, || {
                flag.store(true, Ordering::Relaxed)
            })
            .unwrap_err();
        assert_eq!((mode(&root), mode(&root.join("sub"))), (bits, bits));
        assert_deleted(&d);
    }
}

// A chmod by an owner outside the folder's group would clear setgid for good, so such a folder keeps the kernel's refusal.
#[test]
fn a_setgid_folder_of_another_group_is_never_lent_to() {
    assert!(!crate::runid::caller_in_group(u32::MAX));
    for locked in ["sub", ""] {
        let d = TestDir::new("lend-group");
        let root = item(&d, &["sub/file"]);
        let path = root.join(locked);
        set(&path, 0o2555);
        let before = path.symlink_metadata().unwrap();
        OUTSIDE.with(|value| value.set(true));
        let refused = prepare(&d).unwrap().delete(&d.join("recovery"));
        OUTSIDE.with(|value| value.set(false));
        let shown = refused.unwrap_err().shown();
        assert!(shown.contains("permission denied"), "{locked:?}: {shown}");
        assert_eq!(mode(&path), 0o2555, "{locked:?}");
        if locked == "sub" {
            let after = path.symlink_metadata().unwrap();
            let time = |meta: &Metadata| (meta.ctime(), meta.ctime_nsec());
            assert_eq!(time(&before), time(&after), "its mode was changed");
        }
        assert!(root.join("sub/file").is_file());
        assert_deleted(&d);
    }
}

#[test]
fn a_writable_tree_looks_up_no_folder_and_a_locked_one_is_looked_up_once() {
    let names = ["a/1", "a/2", "a/b/3", "c/4", "c/5"];
    for (locked, expected) in [(None, 0), (Some("c"), 2)] {
        let d = TestDir::new("lend-lookups");
        let root = item(&d, &names);
        if let Some(name) = locked {
            set(&root.join(name), READ_ONLY);
        }
        LOOKUPS.with(|count| count.set(0));
        assert_deleted(&d);
        // The second is the item, asked for when its locked child leaves it.
        assert_eq!(LOOKUPS.with(Cell::get), expected, "{locked:?}");
    }
}

#[test]
fn a_locked_child_whose_removal_fails_goes_back_into_its_locked_folder() {
    let d = TestDir::new("lend-put-back");
    let root = item(&d, &["sub/deep/leaf"]);
    let (sub, deep) = (root.join("sub"), root.join("sub/deep"));
    for path in [&deep, &sub] {
        set(path, READ_ONLY);
    }
    directory_tests::arrive_in("deep");
    prepare(&d)
        .unwrap()
        .delete(&d.join("recovery"))
        .unwrap_err();
    let kept = std::fs::read_to_string(deep.join("arrival")).unwrap();
    assert_eq!(kept, "keep");
    assert_eq!((mode(&deep), mode(&sub)), (READ_ONLY, READ_ONLY));
    assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 1);
    assert!(empty(&d.join("recovery")));
}

fn chosen(d: &TestDir) -> PathBuf {
    let root = d.dir("chosen");
    d.dir("chosen/sub/deep");
    d.file("chosen/sub/one.txt", "selected payload");
    d.file("chosen/sub/deep/leaf", "selected payload");
    for name in ["sub/deep", "sub", ""] {
        set(&root.join(name), READ_ONLY);
    }
    root
}

#[test]
fn a_fuse_tree_with_read_only_folders_is_deleted() {
    for renumber in [false, true] {
        let d = TestDir::new("lend-fuse");
        let root = chosen(&d);
        let _mode = directory_tests::Mode::start(true, renumber);
        path_review(&d, "chosen")
            .delete(&d.dir("recovery"))
            .unwrap();
        assert!(!root.exists());
    }
}

#[test]
fn a_fuse_folder_renumbered_since_its_review_is_still_lent_to() {
    let d = TestDir::new("lend-fuse-inode");
    let root = chosen(&d);
    let _mode = directory_tests::Mode::start(true, false);
    let ino = root.join("sub").symlink_metadata().unwrap().ino();
    directory_tests::change_inode_after_leaf(ino);
    path_review(&d, "chosen")
        .delete(&d.dir("recovery"))
        .unwrap();
    assert!(!root.exists());
}
