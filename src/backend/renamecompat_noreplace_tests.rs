use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn fallback_without_hard_links_moves_by_plain_rename() {
    // A refused link still leaves plain rename available, including after a link-specific EXDEV.
    for code in [EPERM, EOPNOTSUPP, ENOSYS, EMLINK, EXDEV] {
        let d = TestDir::new(&format!("noreplacenolink-{code}"));
        let from = d.file("source.txt", "source body");
        let to = d.join("target.txt");
        test_force_fallback(true);
        test_fail_hard_link(Some(code));
        if code == EPERM {
            test_fail_hard_link_probe(Some(EPERM));
        }
        let outcome = rename_noreplace(&from, &to);
        test_fail_hard_link_probe(None);
        test_force_fallback(false);
        outcome.expect("no hard links still renames through the plain fallback");
        assert!(!from.exists(), "the source goes through the fallback too");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "source body");
    }
}
#[test]
fn fallback_link_collision_stays_eexist() {
    // A raced hard link returns EEXIST without trying a replacing rename.
    let d = TestDir::new("noreplacelinkrace");
    let from = d.file("source.txt", "source body");
    let to = d.join("target.txt");
    test_force_fallback(true);
    test_fail_hard_link(Some(EEXIST));
    let error = rename_noreplace(&from, &to).expect_err("a raced destination stays EEXIST");
    test_force_fallback(false);
    assert_eq!(error.raw_os_error(), Some(EEXIST));
    assert!(from.exists(), "the source stays when the link meets a taken name");
    assert!(to.symlink_metadata().is_err(), "nothing is created under the taken name");
}
#[test]
fn megafs_directory_move_preserves_inode_when_plain_rename_succeeds() {
    use std::os::unix::fs::MetadataExt;
    let d = TestDir::new("megafsdirrename");
    let from = d.dir("source");
    std::fs::write(from.join("inside.txt"), "body").unwrap();
    let inode = from.metadata().unwrap().ino();
    let to = d.join("target");
    test_rename_mount(Some("fuse.megafs"));
    test_force_fallback(true);
    let outcome = rename_path(&from, &to);
    test_force_fallback(false);
    test_rename_mount(None);
    outcome.expect("MEGA moves a directory through the flagless rename");
    assert!(from.symlink_metadata().is_err(), "the source name is gone");
    assert_eq!(std::fs::read_to_string(to.join("inside.txt")).unwrap(), "body");
    assert_eq!(to.metadata().unwrap().ino(), inode, "one inode moved, nothing was copied");
}

#[test]
fn megafs_file_move_preserves_inode_when_hard_links_are_unsupported() {
    use std::os::unix::fs::MetadataExt;
    let d = TestDir::new("megafsfilenolink");
    let from = d.file("source.txt", "body");
    let inode = from.metadata().unwrap().ino();
    let to = d.join("target.txt");
    test_rename_mount(Some("fuse.megafs"));
    test_force_fallback(true);
    test_fail_hard_link(Some(ENOSYS));
    let outcome = rename_path(&from, &to);
    test_force_fallback(false);
    test_rename_mount(None);
    outcome.expect("MEGA moves a file by plain rename when hard links are unsupported");
    assert!(from.symlink_metadata().is_err(), "the source name is gone");
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "body");
    assert_eq!(to.metadata().unwrap().ino(), inode, "one inode moved, nothing was copied");
}

#[test]
fn megafs_move_refuses_occupied_targets_without_changing_either_side() {
    use std::os::unix::fs::MetadataExt;
    let d = TestDir::new("megafstaken");
    let file = d.file("file", "file body");
    let folder = d.dir("folder");
    std::fs::write(folder.join("keep.txt"), "folder body").unwrap();
    let taken = d.file("taken.txt", "taken body");
    let empty = d.dir("empty");
    let full = d.dir("full");
    std::fs::write(full.join("keep.txt"), "full body").unwrap();
    let file_inode = file.metadata().unwrap().ino();
    let folder_inode = folder.metadata().unwrap().ino();
    let taken_inode = taken.metadata().unwrap().ino();
    let empty_inode = empty.metadata().unwrap().ino();
    let full_inode = full.metadata().unwrap().ino();
    test_rename_mount(Some("fuse.megafs"));
    for (from, to) in [(&file, &taken), (&file, &empty), (&folder, &empty), (&folder, &full)] {
        test_force_fallback(true);
        let error = rename_noreplace(from, to).expect_err("an occupied target stays EEXIST");
        assert_eq!(error.raw_os_error(), Some(EEXIST));
        assert_eq!(from.metadata().unwrap().ino(), if from == &file { file_inode } else { folder_inode });
    }
    test_rename_mount(None);
    assert_eq!(file.metadata().unwrap().ino(), file_inode);
    assert_eq!(folder.metadata().unwrap().ino(), folder_inode);
    assert_eq!(taken.metadata().unwrap().ino(), taken_inode);
    assert_eq!(empty.metadata().unwrap().ino(), empty_inode);
    assert_eq!(full.metadata().unwrap().ino(), full_inode);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "file body");
    assert_eq!(std::fs::read_to_string(folder.join("keep.txt")).unwrap(), "folder body");
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "taken body");
    assert!(std::fs::read_dir(&empty).unwrap().next().is_none(), "the empty folder is still empty");
    assert_eq!(std::fs::read_to_string(full.join("keep.txt")).unwrap(), "full body");
}

#[test]
fn megafs_destination_lookup_errors_fail_hard_without_copying() {
    let d = TestDir::new("megafsstaterror");
    let from = d.dir("source");
    std::fs::write(from.join("inside.txt"), "body").unwrap();
    let to = d.join("target");
    test_rename_mount(Some("fuse.megafs"));
    for code in [libc::EACCES, EIO, libc::ESTALE] {
        test_force_fallback(true);
        test_fail_target_stat(code);
        let error = rename_path(&from, &to).expect_err("destination lookup failed");
        assert_eq!(error.where_, "rename");
        assert_eq!(error.msg, crate::error::io_message(&io::Error::from_raw_os_error(code)));
        assert_eq!(std::fs::read_to_string(from.join("inside.txt")).unwrap(), "body");
        assert!(!to.exists());
    }
    test_rename_mount(None);
}

#[test]
fn megafs_falls_back_to_copy_when_plain_rename_returns_einval_or_exdev() {
    use std::os::unix::fs::MetadataExt;
    let d = TestDir::new("megafscopyplain");
    test_rename_mount(Some("fuse.megafs"));
    for code in [EINVAL, libc::EXDEV] {
        let name = format!("source-{code}");
        let from = d.dir(&name);
        std::fs::write(from.join("inside.txt"), "body").unwrap();
        let inode = from.metadata().unwrap().ino();
        let to = d.join(&format!("target-{code}"));
        test_force_fallback(true);
        test_fail_plain_rename(code);
        let outcome = rename_path(&from, &to);
        test_force_fallback(false);
        outcome.unwrap_or_else(|error| panic!("plain rename errno {code}: {}", error.msg));
        assert!(!from.exists());
        assert_eq!(std::fs::read_to_string(to.join("inside.txt")).unwrap(), "body");
        assert_ne!(to.metadata().unwrap().ino(), inode, "errno {code} copied");
    }
    test_rename_mount(None);
}

#[test]
fn self_descendant_moves_fail_hard_before_any_copy() {
    for fstype in ["fuse.megafs", "fuse.rclone"] {
        let d = TestDir::new(&format!("selfdesc-{fstype}"));
        let from = d.dir("source");
        std::fs::write(from.join("inside.txt"), "body").unwrap();
        let alias = d.join("alias");
        std::os::unix::fs::symlink(&from, &alias).unwrap();
        test_rename_mount(Some(fstype));
        for to in [from.join("sub"), from.join("sub/deep"), alias.join("sub")] {
            test_force_fallback(true);
            match try_rename_noreplace(&from, &to) {
                Err(RenameFail::Hard(error)) => assert_eq!(error.raw_os_error(), Some(EINVAL), "{fstype} {}", to.display()),
                Err(RenameFail::CopyEligible(_)) => panic!("{fstype} {} must never copy", to.display()),
                Err(RenameFail::Linked(_)) => panic!("{fstype} {} must never link", to.display()),
                Ok(()) => panic!("{fstype} {} must not move inside itself", to.display()),
            }
            assert_eq!(std::fs::read_to_string(from.join("inside.txt")).unwrap(), "body");
            assert!(!to.exists());
        }
        test_rename_mount(None);
    }
}

#[test]
fn megafs_file_move_falls_through_on_eperm_and_einval_from_hard_link() {
    use std::os::unix::fs::MetadataExt;
    for code in [EPERM, EINVAL] {
        let d = TestDir::new("megafs-link-fallthrough");
        let from = d.file("file.txt", "body");
        let inode = from.metadata().unwrap().ino();
        let to = d.join("moved.txt");
        test_rename_mount(Some("fuse.megafs"));
        test_force_fallback(true);
        test_fail_hard_link(Some(code));
        if code == EPERM {
            test_fail_hard_link_probe(Some(EPERM));
        }
        rename_noreplace(&from, &to).unwrap_or_else(|e| panic!("link errno {code}: {e}"));
        test_fail_hard_link_probe(None);
        test_rename_mount(None);
        assert!(!from.exists());
        assert_eq!(to.metadata().unwrap().ino(), inode);
    }
}

#[test]
fn outward_symlinks_and_parent_dotdot_are_not_self_descendants() {
    let d = TestDir::new("non-self-descendant");
    let outside = d.dir("outside");
    let from = d.dir("source");
    std::fs::write(from.join("keep.txt"), "body").unwrap();
    let escape = from.join("escape");
    std::os::unix::fs::symlink(&outside, &escape).unwrap();
    let via_escape = escape.join("moved");
    test_rename_mount(Some("fuse.megafs"));
    test_force_fallback(true);
    rename_noreplace(&from, &via_escape).expect("outward symlink target is outside source");
    test_rename_mount(None);
    assert!(!from.exists());
    assert!(outside.join("moved/keep.txt").is_file());

    let d2 = TestDir::new("dotdot-sibling");
    let src2 = d2.dir("source");
    std::fs::write(src2.join("keep.txt"), "body").unwrap();
    let sibling = src2.join("..").join("sibling");
    test_rename_mount(Some("fuse.megafs"));
    test_force_fallback(true);
    rename_noreplace(&src2, &sibling).expect("parent dotdot sibling is outside source");
    test_rename_mount(None);
    assert!(d2.join("sibling/keep.txt").is_file());

    let d3 = TestDir::new("dotdot-existing");
    let src3 = d3.dir("source");
    let taken = d3.dir("taken");
    let via_dotdot = src3.join("..").join("taken");
    let err = rename_noreplace(&src3, &via_dotdot).expect_err("occupied sibling stays EEXIST");
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert!(taken.is_dir());
}

#[test]
fn flagless_rename_requires_a_not_found_destination() {
    let d = TestDir::new("rclonestaterror");
    let from = d.dir("source");
    let to = d.join("target");
    test_rename_mount(Some("fuse.rclone"));
    for code in [libc::EACCES, EIO, libc::ESTALE] {
        test_force_fallback(true);
        test_fail_target_stat(code);
        let error = rename_noreplace(&from, &to).expect_err("destination lookup failed");
        assert_eq!(error.raw_os_error(), Some(code));
        assert!(from.is_dir());
        assert!(!to.exists());
    }
    test_rename_mount(None);
}

#[test]
fn rclone_rename_refuses_to_copy_after_destination_lookup_fails() {
    test_rename_mount(Some("fuse.rclone"));
    for code in [EOPNOTSUPP, EINVAL, ENOSYS, EXDEV] {
        let d = TestDir::new("rclone-rename-stat");
        let from = d.dir("source");
        let child = from.join("child");
        std::fs::write(&child, "body").unwrap();
        let to = d.join("target");

        test_force_fallback(true);
        test_fail_target_stat(code);
        let error = rename_path(&from, &to).expect_err("destination lookup must stop the rename");

        assert_eq!(
            error.msg,
            crate::error::io_message(&io::Error::from_raw_os_error(code))
        );
        assert_eq!(std::fs::read_to_string(child).unwrap(), "body");
        assert_eq!(
            to.symlink_metadata().unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
    test_rename_mount(None);
}

#[test]
fn flagless_rename_refuses_a_dangling_destination_symlink() {
    let d = TestDir::new("noreplace-dangling");
    let from = d.file("source", "body");
    let to = d.join("target");
    let missing = d.join("missing");
    std::os::unix::fs::symlink(&missing, &to).unwrap();

    test_force_fallback(true);
    let error = rename_noreplace(&from, &to).expect_err("the dangling link occupies the name");

    assert_eq!(error.raw_os_error(), Some(EEXIST));
    assert_eq!(std::fs::read_link(to).unwrap(), missing);
    assert!(!missing.exists());
    assert_eq!(std::fs::read_to_string(from).unwrap(), "body");
}

#[test]
fn rclone_keeps_eexist_from_plain_rename() {
    let d = TestDir::new("rclonerenamecollision");
    let from = d.dir("source");
    let to = d.join("target");
    test_rename_mount(Some("fuse.rclone"));
    test_force_fallback(true);
    test_fail_plain_rename(EEXIST);
    let error = rename_noreplace(&from, &to).expect_err("the remote refused the rename");
    test_rename_mount(None);
    assert_eq!(error.raw_os_error(), Some(EEXIST));
    assert!(from.is_dir());
    assert!(!to.exists());
}

// Sample input: a.txt hardlinked to A.txt, so rename_path meets one inode under two names.
#[test]
fn a_same_item_rename_refuses_without_losing_a_name() {
    let d = TestDir::new("casetwinrefuse");
    let from = d.file("a.txt", "body");
    let twin = d.join("A.txt");
    std::fs::hard_link(&from, &twin).unwrap();
    let error = rename_path(&from, &twin).expect_err("a second name is a collision, not a move");
    assert_eq!(error.msg, "an item with that name is already here");
    assert_eq!(
        std::fs::read_to_string(&from).unwrap(),
        "body",
        "the source is moved back, not lost",
    );
    assert_eq!(std::fs::read_to_string(&twin).unwrap(), "body", "the twin name is never deleted");
}
// Sample input: the same hardlink pair with the move-back forced to fail strands temp.
#[test]
fn a_failed_twin_move_back_names_its_temp() {
    let d = TestDir::new("casetwinstranded");
    let from = d.file("a.txt", "body");
    let twin = d.join("A.txt");
    std::fs::hard_link(&from, &twin).unwrap();
    test_fail_twin_back();
    let error = rename_path(&from, &twin).expect_err("a failed move-back strands the file");
    assert_eq!(error.where_, STRANDED, "a stranded twin answers its own kind");
    assert_eq!(error.path, from.to_string_lossy(), "the stranded error names the source");
    assert!(
        error.msg.starts_with("the file was left as .flea-case-"),
        "msg names temp leaf: {}",
        error.msg,
    );
    assert!(
        error.msg.ends_with("the drive could not read or write the data"),
        "msg carries move-back cause: {}",
        error.msg,
    );
    let leaf = error.msg.split(" as ").nth(1).unwrap().split(" in ").next().unwrap();
    assert!(d.path().join(leaf).is_file(), "the temp holds the file");
}
// Sample input: alias/a.txt reaches the same source through a directory symlink.
#[test]
fn a_failed_twin_forward_step_names_its_temp() {
    let d = TestDir::new("casetwinforward");
    let from = d.file("a.txt", "body");
    let alias = d.path().join("alias");
    std::os::unix::fs::symlink(d.path(), &alias).unwrap();
    let to = alias.join("a.txt");
    test_fail_twin_forward();
    test_fail_twin_back();
    let error = rename_path(&from, &to).expect_err("a failed forward step strands the file");
    assert_eq!(error.where_, STRANDED, "a stranded twin answers its own kind");
    assert_eq!(error.path, from.to_string_lossy(), "the stranded error names the source");
    assert!(
        error.msg.starts_with("the file was left as .flea-case-"),
        "msg names temp leaf: {}",
        error.msg,
    );
    assert!(
        error.msg.ends_with("the drive could not read or write the data"),
        "msg carries move-back cause: {}",
        error.msg,
    );
    let leaf = error.msg.split(" as ").nth(1).unwrap().split(" in ").next().unwrap();
    assert!(d.path().join(leaf).is_file(), "the temp holds the file");
    assert!(
        to.symlink_metadata().is_err(),
        "the alias names nothing once the source moved, so the forward arm ran",
    );
}
