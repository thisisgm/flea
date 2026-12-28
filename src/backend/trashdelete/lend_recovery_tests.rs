// Recovery takes back the bit Flea lent and marked, and no other: not a user's chmod, a restore's folder, or a later folder on the same inode.
use super::*;
use std::panic::{catch_unwind, AssertUnwindSafe};

// The steps of the first lend, which claims a read-only item.
const LENT: usize = 1;

pub(super) fn locked_item(d: &TestDir) -> PathBuf {
    let root = item(d, &["sub/leaf", "sub/other"]);
    for path in [root.join("sub"), root.clone()] {
        set(&path, READ_ONLY);
    }
    root
}
// Runs `work` as a process killed at the chosen lend step, or answers false where it ends first.
fn killed_at(step: usize, work: impl FnOnce()) -> bool {
    CRASH.with(|value| value.set(Some(step)));
    let stopped = catch_unwind(AssertUnwindSafe(work)).is_err();
    CRASH.with(|value| value.set(None));
    stopped
}
fn any_lent(folder: &Path) -> bool {
    std::fs::read_dir(folder).unwrap().flatten().any(|entry| {
        let path = entry.path();
        entry.file_type().unwrap().is_dir() && (mode(&path) == WRITABLE || any_lent(&path))
    })
}
pub(super) fn assert_reviewed_modes(root: &Path, step: usize) {
    for path in [root.to_path_buf(), root.join("sub")] {
        if path.exists() {
            assert_eq!(mode(&path), READ_ONLY, "step {step}: {}", path.display());
        }
    }
}
pub(super) fn assert_recovered(d: &TestDir) {
    let report = recover(&d.join("recovery")).unwrap();
    assert_eq!(report.failures, Vec::<String>::new());
    assert_eq!(report.recovered, 1);
    assert!(empty(&d.join("recovery")));
}
pub(super) fn quarantine(d: &TestDir) -> PathBuf {
    let entries = std::fs::read_dir(d.join("files")).unwrap().flatten();
    let mut names = entries.map(|entry| entry.path());
    names
        .find(|path| path.file_name().unwrap().to_str().unwrap().starts_with('.'))
        .unwrap()
}

#[test]
fn a_delete_killed_at_any_step_of_a_lend_recovers_every_reviewed_mode() {
    let (mut step, mut lent) = (0, 0);
    loop {
        let d = TestDir::new("lend-crash");
        let root = locked_item(&d);
        let reviewed = prepare(&d).unwrap();
        if !killed_at(step, || reviewed.delete(&d.join("recovery")).unwrap()) {
            break;
        }
        lent += usize::from(any_lent(&d.join("files")));
        assert_recovered(&d);
        assert!(root.is_dir() && d.join("info/item.trashinfo").is_file());
        assert_eq!(std::fs::read_dir(d.join("files")).unwrap().count(), 1);
        assert_reviewed_modes(&root, step);
        assert_deleted(&d);
        step += 1;
    }
    assert!(step > 8 && lent > 4, "{step} steps, {lent} with a lent bit");
}

#[test]
fn a_fuse_delete_killed_at_any_step_of_a_lend_recovers_every_reviewed_mode() {
    let _mode = directory_tests::Mode::start(true, false);
    let mut step = 0;
    loop {
        let d = TestDir::new("lend-crash-fuse");
        let root = locked_item(&d);
        let (review, recovery) = (path_review(&d, "files/item"), d.join("recovery"));
        if !killed_at(step, || review.delete(&recovery).unwrap()) {
            break;
        }
        assert_recovered(&d);
        assert!(root.is_dir());
        assert_reviewed_modes(&root, step);
        path_review(&d, "files/item").delete(&recovery).unwrap();
        assert!(!root.exists());
        step += 1;
    }
    assert!(step > 8, "{step} steps");
}

#[test]
fn a_recovery_killed_at_any_step_of_a_lend_is_finished_by_the_next() {
    let mut step = 0;
    loop {
        let d = TestDir::new("lend-crash-recovery");
        let root = locked_item(&d);
        let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
        directory_tests::interrupt_at("leaf");
        assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
        if !killed_at(step, || assert_recovered(&d)) {
            break;
        }
        assert_recovered(&d);
        assert!(root.join("sub/leaf").is_file());
        assert_reviewed_modes(&root, step);
        step += 1;
    }
    assert!(step > 6, "{step} steps");
}

fn refuses_untouched(d: &TestDir, path: &Path, case: &str) {
    let before = touched(path);
    let report = recover(&d.join("recovery")).unwrap();
    assert_eq!((report.recovered, report.failures.len()), (0, 1), "{case}");
    assert_eq!(touched(path), before, "{case}");
}

#[test]
fn a_restore_never_takes_back_a_write_bit() {
    for forged in [false, true] {
        let d = TestDir::new("lend-restore");
        let root = locked_item(&d);
        let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
        let stopped = catch_unwind(AssertUnwindSafe(|| {
            reviewed.restore_after(Path::new("/original"), &recovery, || panic!("killed"))
        }));
        assert!(stopped.is_err());
        if forged {
            let marker = marks::name(0, &root.symlink_metadata().unwrap());
            std::fs::write(quarantine(&d).join(marker), "").unwrap();
            // With the tree a delete's record holds, only the record's own destination says that nothing was lent.
            let record = std::fs::read_dir(&recovery).unwrap().next();
            let path = record.unwrap().unwrap().path();
            let mut record = Manifest::open_inactive(&path).unwrap().unwrap();
            let tree = reviewed.tree.as_ref().unwrap();
            let mut offset = tree.start();
            while let Some(node) = tree.next(&mut offset).unwrap() {
                record.append(&node).unwrap();
            }
        }
        set(&root, WRITABLE);
        refuses_untouched(&d, &root, "restore");
        assert_eq!(mode(&root), WRITABLE);
    }
}

#[test]
fn a_write_bit_the_user_set_after_a_crash_without_a_marker_is_kept() {
    let d = TestDir::new("lend-user-chmod");
    let root = locked_item(&d);
    let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
    let stopped = catch_unwind(AssertUnwindSafe(|| {
        reviewed.delete_after(&recovery, || panic!("killed"))
    }));
    assert!(stopped.is_err());
    set(&root, WRITABLE);
    refuses_untouched(&d, &root, "no marker");
    assert_eq!(mode(&root), WRITABLE);
}

// The item lent at its own name with its marker, as a kill between the chmod and the claim leaves it.
pub(super) fn lent_at_source(d: &TestDir) -> (PathBuf, PathBuf) {
    let root = item(d, &["leaf"]);
    set(&root, READ_ONLY);
    let reviewed = prepare(d).unwrap();
    assert!(killed_at(LENT, || reviewed
        .delete(&d.join("recovery"))
        .unwrap()));
    assert_eq!(mode(&root), WRITABLE);
    let marker = std::fs::read_dir(quarantine(d)).unwrap().next();
    (root, marker.unwrap().unwrap().path())
}
fn mark_as(marker: &Path, folder: &Path) {
    let name = marks::name(0, &folder.symlink_metadata().unwrap());
    std::fs::rename(marker, marker.with_file_name(name)).unwrap();
}

#[test]
fn a_marked_folder_whose_mode_or_birth_differs_is_left_alone() {
    for bits in [0o711, 0o775, 0o700, 0o1755] {
        let d = TestDir::new("lend-marked-mode");
        let (root, _) = lent_at_source(&d);
        set(&root, bits);
        refuses_untouched(&d, &root, "mode");
    }
    for born in ["1", "unknown"] {
        let d = TestDir::new("lend-marked-birth");
        let (root, marker) = lent_at_source(&d);
        std::fs::rename(&marker, marker.with_file_name(format!("lent-0-{born}"))).unwrap();
        refuses_untouched(&d, &root, born);
    }
}

#[test]
fn a_new_folder_at_the_lent_name_keeps_its_mode() {
    // ext4 gives a new folder the freed inode at once; tmpfs does not, and the birth time covers both.
    for reuse in [true, false] {
        let d = TestDir::new("lend-new-folder");
        let (root, marker) = lent_at_source(&d);
        // Birth times come from the kernel's tick, at most 10 ms, and no person replaces a folder within the one that made it.
        std::thread::sleep(std::time::Duration::from_millis(30));
        if reuse {
            std::fs::remove_file(root.join("leaf")).unwrap();
            std::fs::remove_dir(&root).unwrap();
        } else {
            std::fs::rename(&root, d.join("kept")).unwrap();
        }
        d.dir("files/item");
        set(&root, WRITABLE);
        if !reuse {
            mark_as(&marker, &root);
        }
        let before = touched(&root);
        recover(&d.join("recovery")).unwrap();
        assert_eq!(touched(&root), before, "reuse {reuse}");
    }
}

#[test]
fn a_mode_changed_while_recovery_returns_a_child_is_not_lent_to() {
    let d = TestDir::new("lend-recovery-race");
    let root = locked_item(&d);
    let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
    let held = open_dir(&root.join("sub")).unwrap();
    directory_tests::interrupt_at("leaf");
    assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
    directory_tests::lock_after_leaf(held.try_clone().unwrap());
    let report = recover(&recovery).unwrap();
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert_eq!(held.metadata().unwrap().mode() & PERMISSIONS, 0o500);
    assert!(quarantine(&d).join("payload/sub").is_dir());
    chmod(&held, READ_ONLY).unwrap();
    assert_recovered(&d);
    assert!(root.join("sub/leaf").is_file());
}

#[test]
fn a_lend_is_taken_back_after_the_device_number_changes() {
    let d = TestDir::new("lend-remounted");
    let root = locked_item(&d);
    let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
    directory_tests::interrupt_at("leaf");
    assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
    assert_eq!(mode(&quarantine(&d).join("payload/sub")), WRITABLE);
    let journal = std::fs::read_dir(&recovery).unwrap().next().unwrap().unwrap().path();
    super::super::recovery::mount_view::remount_record(d.path(), &journal);
    assert_recovered(&d);
    assert_eq!(mode(&root), READ_ONLY);
    assert_eq!(mode(&root.join("sub")), READ_ONLY);
}

#[test]
fn a_renumbered_read_only_folder_is_lent_to_again_after_a_remount() {
    use super::super::recovery::mount_view::{edit_record, remount_record, Fuse};
    // The folder that takes its child back, then also the item itself, which is lent to as it moves.
    for renumbered in [&["sub"][..], &["sub", "payload", ""]] {
        let d = TestDir::new("lend-renumbered");
        let root = locked_item(&d);
        let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
        directory_tests::interrupt_at("leaf");
        assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
        let claimed = quarantine(&d);
        assert_eq!(mode(&claimed.join("payload/sub")), WRITABLE);
        assert!(lent_marker(&claimed).is_file());
        let journal = std::fs::read_dir(&recovery).unwrap().next().unwrap().unwrap().path();
        remount_record(d.path(), &journal);
        edit_record(&journal, |name, identity| {
            if renumbered.contains(&name) {
                identity.ino += 1;
            }
        });
        let _fuse = Fuse::on();
        assert_recovered(&d);
        assert!(root.join("sub/leaf").is_file() && !claimed.exists());
        assert_eq!((mode(&root), mode(&root.join("sub"))), (READ_ONLY, READ_ONLY));
    }
}

fn lent_marker(claimed: &Path) -> PathBuf {
    std::fs::read_dir(claimed)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("lent-")
        })
        .unwrap()
}

#[test]
fn a_blocked_parent_keeps_its_marker_until_access_returns() {
    for bits in [0o600, 0o000] {
        let d = TestDir::new("lend-blocked-parent");
        let root = locked_item(&d);
        let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
        directory_tests::interrupt_at("leaf");
        assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
        let claimed = quarantine(&d);
        let payload = claimed.join("payload");
        let marker = lent_marker(&claimed);
        assert_eq!(mode(&payload.join("sub")), WRITABLE, "{bits:o}");
        set(&payload, bits);
        let report = recover(&recovery).unwrap();
        assert_eq!(
            (report.recovered, report.failures.len()),
            (0, 1),
            "{bits:o}"
        );
        assert!(marker.is_file(), "marker kept for {bits:o}");
        set(&payload, READ_ONLY);
        assert_recovered(&d);
        assert_eq!(mode(&root.join("sub")), READ_ONLY, "{bits:o}");
        assert!(root.join("sub/leaf").is_file(), "{bits:o}");
        assert_deleted(&d);
    }
}

#[test]
fn a_non_folder_or_symlink_at_another_place_does_not_block_take_back() {
    for symlink in [false, true] {
        let d = TestDir::new("lend-absent-place");
        let root = locked_item(&d);
        let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
        directory_tests::interrupt_at("leaf");
        assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
        let claimed = quarantine(&d);
        let payload = claimed.join("payload");
        let marker = lent_marker(&claimed);
        let outside = d.dir("outside");
        set(&outside, WRITABLE);
        if symlink {
            std::os::unix::fs::symlink(&outside, &root).unwrap();
        } else {
            std::fs::write(&root, "decoy").unwrap();
        }
        let before = touched(&outside);
        let report = recover(&recovery).unwrap();
        assert_eq!((report.recovered, report.failures.len()), (0, 1));
        assert_eq!(mode(&payload.join("sub")), READ_ONLY);
        assert!(!marker.exists());
        assert_eq!(touched(&outside), before);
        std::fs::remove_file(&root).unwrap();
        assert_recovered(&d);
        assert_eq!(mode(&root.join("sub")), READ_ONLY);
        assert!(root.join("sub/leaf").is_file());
    }
}

#[test]
fn multi_level_markers_stay_intact_when_a_lent_parent_loses_search() {
    let d = TestDir::new("lend-multilevel-blocked");
    let root = item(&d, &["sub/leaf"]);
    for path in [root.join("sub"), root.clone()] {
        set(&path, READ_ONLY);
    }
    let (reviewed, recovery) = (prepare(&d).unwrap(), d.join("recovery"));
    directory_tests::interrupt_at("leaf");
    assert!(catch_unwind(AssertUnwindSafe(|| reviewed.delete(&recovery))).is_err());
    let claimed = quarantine(&d);
    let payload = claimed.join("payload");
    let sub_marker = lent_marker(&claimed);
    let root_marker = claimed.join(marks::name(0, &payload.symlink_metadata().unwrap()));
    std::fs::write(&root_marker, "").unwrap();
    set(&payload, 0o600);
    let report = recover(&recovery).unwrap();
    assert_eq!((report.recovered, report.failures.len()), (0, 1));
    assert!(sub_marker.is_file() && root_marker.is_file());
    set(&payload, WRITABLE);
    assert_recovered(&d);
    assert_eq!(
        (mode(&root), mode(&root.join("sub"))),
        (READ_ONLY, READ_ONLY)
    );
    assert!(root.join("sub/leaf").is_file());
    assert_deleted(&d);
}
