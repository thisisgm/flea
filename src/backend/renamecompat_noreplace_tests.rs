use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn fallback_without_hard_links_moves_by_plain_rename() {
    // EPERM, EOPNOTSUPP, ENOSYS and EMLINK all mean the filesystem holds no hard links.
    for code in [EPERM, EOPNOTSUPP, ENOSYS, EMLINK] {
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
// Sample input: forced EINVAL on a copy-fallback mount answers EINVAL, so rename_path copies.
#[test]
fn a_copy_fallback_mount_keeps_its_einval_for_the_copy_path() {
    let d = TestDir::new("noreplacecopyfallback");
    let from = d.dir("source");
    std::fs::write(from.join("inside.txt"), "body").unwrap();
    let to = d.join("target");
    test_force_fallback(true);
    test_force_copy_fallback(true);
    let error = rename_noreplace(&from, &to).expect_err("a copy-fallback mount keeps EINVAL");
    test_force_copy_fallback(false);
    test_force_fallback(false);
    assert_eq!(error.raw_os_error(), Some(EINVAL), "rclone and megafs stay on copy_then_remove");
    assert!(from.join("inside.txt").is_file(), "the source stays until the copy path runs");
    assert!(to.symlink_metadata().is_err(), "the fallback creates nothing on this path");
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
