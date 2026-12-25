use super::*;
use crate::backend::{menu_actions::Selected, menudelete, renamecompat, testdir::TestDir};
use std::os::unix::fs::{symlink, PermissionsExt};

struct NoReplaceMount;
impl NoReplaceMount {
    fn start(errno: i32, fuse: bool) -> Self {
        FORCE_RENAMEAT2.with(|code| code.set(Some(errno)));
        SIMULATED_FUSE.with(|flag| flag.set(fuse));
        renamecompat::test_fail_renameat2(errno);
        Self
    }
}
impl Drop for NoReplaceMount {
    fn drop(&mut self) {
        FORCE_RENAMEAT2.with(|code| code.set(None));
        SIMULATED_FUSE.with(|flag| flag.set(false));
        renamecompat::test_force_fallback(false);
        renamecompat::test_fail_hard_link(None);
    }
}

fn prepare(d: &TestDir, path: &Path) -> PathReview {
    assert!(path.is_absolute() && path.starts_with(d.path()));
    assert!(d.path().join(".flea-test-sandbox").is_file());
    PathReview::prepare(
        path.to_path_buf(),
        &mut Manifest::new(d.path()).unwrap(),
        d.path(),
        &Cancellation::default(),
    )
    .unwrap()
    .0
}

#[test]
fn permanent_delete_file_succeeds_when_rename_noreplace_is_unsupported() {
    for errno in [EINVAL, EOPNOTSUPP] {
        let d = TestDir::new(&format!("claim-noreplace-file-{errno}"));
        let path = d.file("chosen.txt", "selected payload");
        let _mount = NoReplaceMount::start(errno, true);
        let review = prepare(&d, &path);
        assert!(review.held.is_some());
        review.delete(&d.dir("recovery")).unwrap();
        assert!(!path.exists());
    }
}

#[test]
fn permanent_delete_renumbered_file_succeeds_when_rename_noreplace_is_unsupported() {
    let d = TestDir::new("claim-noreplace-renumber");
    let path = d.file("chosen.txt", "selected payload");
    let _mount = NoReplaceMount::start(EINVAL, false);
    let _renumber = claim_tests::Renumber::start();
    let review = prepare(&d, &path);
    review.delete(&d.dir("recovery")).unwrap();
    assert!(!path.exists());
}

#[test]
fn permanent_delete_directory_tree_succeeds_when_rename_noreplace_is_unsupported() {
    let d = TestDir::new("claim-noreplace-tree");
    let root = d.dir("tree");
    d.dir("tree/sub/deep");
    d.file("tree/a.txt", "alpha");
    d.file("tree/sub/b.txt", "beta");
    d.file("tree/sub/deep/c.txt", "gamma");
    let outside = d.file("outside.txt", "keep");
    symlink(&outside, root.join("link")).unwrap();
    let _mount = NoReplaceMount::start(EINVAL, true);
    let review = prepare(&d, &root);
    review.delete(&d.dir("recovery")).unwrap();
    assert!(!root.exists());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep");
}

#[test]
fn permanent_delete_refuses_changes_and_swaps_when_rename_noreplace_is_unsupported() {
    let d = TestDir::new("claim-noreplace-refusals");
    let cancel = Cancellation::default();
    let _mount = NoReplaceMount::start(EINVAL, true);

    // Replacement with matching size and mtime right before claim.
    let swapped = d.file("swapped.txt", "selected payload");
    let saved = d.join("swapped-saved");
    let replacement = d.file("replacement.txt", "different bytes!");
    let meta = swapped.symlink_metadata().unwrap();
    File::open(&replacement)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(meta.modified().unwrap()))
        .unwrap();
    let review = prepare(&d, &swapped);
    let refused = review
        .delete_after(&d.dir("rec-swap"), || {
            std::fs::rename(&swapped, &saved).unwrap();
            std::fs::rename(&replacement, &swapped).unwrap();
        })
        .unwrap_err();
    assert_eq!(refused.outcome(), &Outcome::ItemChanged);
    assert_eq!(
        std::fs::read_to_string(&swapped).unwrap(),
        "different bytes!"
    );
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "selected payload");

    let edited = d.file("edited.txt", "before");
    let r_edit = menudelete::Review::prepare(
        &[Selected::inspect(edited.to_str().unwrap()).unwrap()],
        d.path(),
        &cancel,
    )
    .unwrap();
    std::fs::write(&edited, "after edit").unwrap();
    assert!(r_edit.delete(&d.dir("rec-edit"), &cancel).is_err());
    assert_eq!(std::fs::read_to_string(&edited).unwrap(), "after edit");

    let moved = d.file("moved.txt", "body");
    let moved_to = d.join("moved-away.txt");
    let r_move = menudelete::Review::prepare(
        &[Selected::inspect(moved.to_str().unwrap()).unwrap()],
        d.path(),
        &cancel,
    )
    .unwrap();
    std::fs::rename(&moved, &moved_to).unwrap();
    assert!(r_move.delete(&d.dir("rec-move"), &cancel).is_err());
    assert_eq!(std::fs::read_to_string(&moved_to).unwrap(), "body");

    let locked = d.file("locked.txt", "body");
    let r_lock = menudelete::Review::prepare(
        &[Selected::inspect(locked.to_str().unwrap()).unwrap()],
        d.path(),
        &cancel,
    )
    .unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(r_lock.delete(&d.dir("rec-lock"), &cancel).is_err());
    assert_eq!(std::fs::read_to_string(&locked).unwrap(), "body");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();

    let folder = d.dir("gained");
    d.file("gained/old.txt", "old");
    let r_dir = menudelete::Review::prepare(
        &[Selected::inspect(folder.to_str().unwrap()).unwrap()],
        d.path(),
        &cancel,
    )
    .unwrap();
    d.file("gained/new.txt", "new");
    assert!(r_dir.delete(&d.dir("rec-dir"), &cancel).is_err());
    assert!(folder.join("old.txt").is_file() && folder.join("new.txt").is_file());
}

#[test]
fn private_quarantine_claim_refuses_occupied_target_including_dangling_symlink() {
    let d = TestDir::new("claim-noreplace-occupied");
    let src = d.file("source.txt", "source body");
    let stage = d.dir("stage");
    let existing = d.file("stage/taken", "existing body");
    let dangling = stage.join("dangling");
    let missing = d.join("missing-target");
    symlink(&missing, &dangling).unwrap();
    let parent = open_dir(d.path()).unwrap();
    let quarantine = open_dir(&stage).unwrap();
    let _mount = NoReplaceMount::start(EINVAL, true);

    for name in [OsStr::new("taken"), OsStr::new("dangling")] {
        let (kind, _) =
            claim_rename_raw(&parent, OsStr::new("source.txt"), &quarantine, name).unwrap_err();
        assert_eq!(kind, ErrorKind::AlreadyExists);
    }
    assert_eq!(std::fs::read_to_string(&src).unwrap(), "source body");
    assert_eq!(std::fs::read_to_string(&existing).unwrap(), "existing body");
    assert_eq!(std::fs::read_link(&dangling).unwrap(), missing);
}

#[test]
fn shared_rename_keeps_hard_link_no_clobber_fallback() {
    let d = TestDir::new("claim-noreplace-shared");
    let src = d.file("source.txt", "source body");
    let dst = d.dir("dest");
    let parent = open_dir(d.path()).unwrap();
    let dest = open_dir(&dst).unwrap();
    let _mount = NoReplaceMount::start(EINVAL, false);
    renamecompat::test_fail_hard_link(Some(libc::EEXIST));
    let (kind, _) = rename_claim(
        &parent,
        OsStr::new("source.txt"),
        &dest,
        OsStr::new("taken"),
    )
    .unwrap_err();
    assert_eq!(kind, ErrorKind::AlreadyExists);
    assert!(src.is_file() && !dst.join("taken").exists());
}

#[test]
fn permanent_delete_batch_of_files_and_link_succeeds_when_rename_noreplace_is_unsupported() {
    let d = TestDir::new("claim-noreplace-batch");
    let cancel = Cancellation::default();
    let target = d.file("target.txt", "untouched");
    let link = d.join("link.txt");
    symlink(&target, &link).unwrap();
    let mut paths: Vec<PathBuf> = (0..20)
        .map(|i| d.file(&format!("f{i:02}.txt"), &format!("payload {i}")))
        .collect();
    paths.push(link.clone());
    let _mount = NoReplaceMount::start(EINVAL, true);
    let selected: Vec<Selected> = paths
        .iter()
        .map(|p| Selected::inspect(p.to_str().unwrap()).unwrap())
        .collect();
    let review = menudelete::Review::prepare(&selected, d.path(), &cancel).unwrap();
    let reply = review.delete(&d.dir("recovery"), &cancel).unwrap();
    assert!(
        reply.contains(r#""deleted":21,"failed":0,"cancelled":false"#),
        "{reply}"
    );
    assert!(paths.iter().all(|p| p.symlink_metadata().is_err()));
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");
}

#[test]
fn trash_delete_succeeds_when_rename_noreplace_is_unsupported() {
    let d = TestDir::new("claim-noreplace-trash");
    d.dir("files");
    d.dir("info");
    let path = d.file("files/item.txt", "trashed payload");
    let info = d.file(
        "info/item.txt.trashinfo",
        "[Trash Info]\nPath=/original/item.txt\n",
    );
    let meta = path.symlink_metadata().unwrap();
    let mut reviewed =
        Reviewed::inspect(path.clone(), &format!("l{}:{}", meta.dev(), meta.ino())).unwrap();
    reviewed
        .snapshot(
            &mut Manifest::new(d.path()).unwrap(),
            d.path(),
            &Cancellation::default(),
        )
        .unwrap();
    let _mount = NoReplaceMount::start(EINVAL, true);
    reviewed.delete(&d.dir("recovery")).unwrap();
    assert!(!path.exists() && !info.exists());
}
