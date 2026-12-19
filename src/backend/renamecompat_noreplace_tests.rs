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
        let outcome = rename_noreplace(&from, &to);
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
fn megafs_keeps_einval_before_the_flagless_fallback() {
    let d = TestDir::new("megafsnoreplace");
    let file = d.file("file", "body");
    let directory = d.dir("directory");
    let target = d.join("target");
    test_rename_mount(Some("fuse.megafs"));
    for source in [&file, &directory] {
        test_force_fallback(true);
        let error = rename_noreplace(source, &target).expect_err("MEGA keeps EINVAL");
        assert_eq!(error.raw_os_error(), Some(EINVAL));
        assert!(source.exists());
        assert!(!target.exists());
    }
    test_rename_mount(None);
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
