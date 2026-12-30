use super::copy::{after_failed_removal, remove_source};
use super::*;
use crate::backend::copyfile::Made;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

#[test]
fn webdav_copy_fallback_refuses_to_remove_an_existing_destination() {
    let d = TestDir::new("webdavrenameclobber");
    let from = d.file("source.txt", "source body");
    let to = d.file("target.txt", "target body");
    d.assert_contains(&from);
    d.assert_contains(&to);
    let error = copy_then_remove(&from, &to)
        .expect_err("the fallback must refuse an existing destination");
    assert_eq!(
        error.msg, "already exists",
        "the exclusive create's EEXIST is what tells this refusal from any other copy failure"
    );
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "target body");
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "source body");
}
#[test]
fn copied_directory_rename_refuses_an_existing_empty_directory() {
    let d = TestDir::new("copyrenameclobber");
    let source = d.dir("source");
    std::fs::write(source.join("source.txt"), "source body").unwrap();
    let target = d.dir("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    let error = copy_then_remove(&source, &target).expect_err("must refuse");
    assert_eq!(error.where_, "rename");
    assert_eq!(
        error.msg, "already exists",
        "the directory create's EEXIST is what tells this refusal from any other copy failure"
    );
    assert!(source.join("source.txt").is_file(), "the source tree stays complete");
    assert!(target.is_dir(), "the directory that owned the target name stays in place");
}
#[test]
fn copied_directory_rename_moves_the_tree_and_the_same_path_reverses_it() {
    let d = TestDir::new("copyrename");
    let source = d.dir("source");
    let nested = source.join("nested");
    std::fs::create_dir(&nested).unwrap();
    std::fs::write(nested.join("inside.txt"), "body").unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    copy_then_remove(&source, &target).expect("rename by exclusive copy");
    assert!(!source.exists());
    assert_eq!(std::fs::read_to_string(target.join("nested/inside.txt")).unwrap(), "body");

    d.assert_contains(&source);
    d.assert_contains(&target);
    copy_then_remove(&target, &source).expect("undo by exclusive copy");
    assert!(!target.exists());
    assert_eq!(std::fs::read_to_string(source.join("nested/inside.txt")).unwrap(), "body");
}
#[test]
fn copied_directory_rename_removes_its_partial_target_after_copy_failure() {
    let d = TestDir::new("copyrenamepartial");
    let source = d.dir("source");
    // A socket used to be the failure here, until backend/copynode.rs learned to recreate one;
    // a file with no permission bits answers EACCES to open(2) for every uid but root instead.
    let child = source.join("unreadable");
    std::fs::write(&child, "body").unwrap();
    std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o000)).unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    let error = copy_then_remove(&source, &target)
        .expect_err("an unreadable child cannot be copied");
    assert!(child.exists(), "the source remains after a failed copy");
    assert!(!target.exists(), "the failed rename leaves no unjournaled partial target");
    assert_eq!(
        error.path,
        child.to_string_lossy(),
        "the copy failed on a child, so the target directory the cleanup removed had been created"
    );
}
#[test]
fn a_partial_copy_that_will_not_go_is_named_in_the_error() {
    let _in_place = crate::backend::copystage_tests::in_place();
    let d = TestDir::new("copyrenamepartialkept");
    let source = d.dir("source");
    let child = source.join("unreadable");
    std::fs::write(&child, "body").unwrap();
    std::fs::set_permissions(&child, std::fs::Permissions::from_mode(0o000)).unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    FAIL_TAKE_BACK.with(|fail| fail.set(true));
    let copied = copy_then_remove(&source, &target);
    FAIL_TAKE_BACK.with(|fail| fail.set(false));
    let error = copied.expect_err("an unreadable child cannot be copied");
    assert!(
        error.msg.ends_with("; the partial copy could not be removed: test refused the take-back"),
        "{}",
        error.msg,
    );
    assert_eq!(error.path, target.to_string_lossy(), "the leftover is named by its own path");
}
// corner: runs as a plain user, where a directory without its write bit cannot remove its child.
#[test]
fn a_directory_rename_refuses_a_source_that_cannot_give_up_its_children() {
    let d = TestDir::new("copyrenameremove");
    let source = d.dir("source");
    std::fs::write(source.join("inside.txt"), "body").unwrap();
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o555)).unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    crate::backend::copyfile::test_take_buffers();
    // Drive the item's preflight through rename_path, the same dispatch that stages use.
    test_force_fallback(true);
    test_force_copy_fallback(true);
    let renamed = rename_path(&source, &target);
    test_force_copy_fallback(false);
    test_force_fallback(false);
    let error = renamed.expect_err("the source cannot be emptied");
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        (error.where_.as_str(), error.msg.as_str()),
        ("rename", "permission denied"),
        "refused before anything copied",
    );
    assert_eq!(std::fs::read_to_string(source.join("inside.txt")).unwrap(), "body");
    assert!(
        !target.exists() && crate::backend::copyfile::test_take_buffers().is_empty(),
        "nothing was read, so no copy was made",
    );
}

// corner: runs as a plain user, where a directory with no write bit cannot lose the child it holds.
#[test]
fn a_directory_rename_out_of_a_read_only_folder_keeps_every_child() {
    let d = TestDir::new("copyrenameremnant");
    let hold = d.dir("hold");
    let source = hold.join("source");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(source.join("alpha.txt"), "alpha").unwrap();
    std::fs::write(source.join("beta.txt"), "beta").unwrap();
    let target = d.join("target");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o555)).unwrap();
    d.assert_contains(&source);
    d.assert_contains(&target);
    crate::backend::copyfile::test_take_buffers();
    let error = copy_then_remove(&source, &target)
        .expect_err("the folder will not let the source go");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!((error.where_.as_str(), error.msg.as_str()), ("rename", "permission denied"));
    assert_eq!(
        std::fs::read_to_string(source.join("alpha.txt")).unwrap(),
        "alpha",
        "the source lost nothing",
    );
    assert_eq!(std::fs::read_to_string(source.join("beta.txt")).unwrap(), "beta");
    assert!(
        !target.exists() && crate::backend::copyfile::test_take_buffers().is_empty(),
        "refused before a byte was read",
    );
}

// corner: runs as a plain user, where a directory without its write bit cannot remove its child.
#[test]
fn a_file_rename_takes_its_copy_back_when_the_source_will_not_go() {
    let d = TestDir::new("copyrenamefileremove");
    let hold = d.dir("hold");
    let source = hold.join("source.txt");
    std::fs::write(&source, "body").unwrap();
    let target = d.join("target.txt");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o555)).unwrap();
    d.assert_contains(&source);
    d.assert_contains(&target);
    let error = copy_then_remove(&source, &target).expect_err("source removal must fail");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(error.where_, "rename", "remove_file is atomic, so the source is provably whole");
    assert_eq!(
        error.msg, "permission denied",
        "the removal's EACCES is what tells this arm from a copy failure, which answers rename too"
    );
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "body");
    assert!(
        !target.exists(),
        "the copy is taken back rather than left as an unjournalled duplicate",
    );
}

// Run as a plain user because root can unlink a child from a read-only directory.
#[test]
fn a_symlink_rename_takes_its_copy_back_when_the_source_will_not_go() {
    let d = TestDir::new("copyrenamesymlinkremove");
    let payload = d.file("payload.txt", "body");
    let hold = d.dir("hold");
    let source = hold.join("source");
    std::os::unix::fs::symlink(&payload, &source).unwrap();
    let target = d.join("target");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o555)).unwrap();
    d.assert_contains(&source);
    d.assert_contains(&target);
    let error = copy_then_remove(&source, &target).expect_err("source removal must fail");
    std::fs::set_permissions(&hold, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        error.where_,
        "rename",
        "one unlink removes a symlink too, so the source is provably whole",
    );
    assert_eq!(
        error.msg, "permission denied",
        "the removal's EACCES is what tells this arm from a copy failure, which answers rename too"
    );
    assert_eq!(std::fs::read_link(&source).unwrap(), payload);
    assert!(
        target.symlink_metadata().is_err(),
        "the copy is taken back rather than left as an unjournalled duplicate",
    );
}
#[test]
fn a_dir_flush_failure_takes_the_landed_copy_back() {
    let d = TestDir::new("copyrenameflush");
    let source = d.dir("source");
    std::fs::write(source.join("inside.txt"), "body").unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    crate::backend::durable::test_reset();
    crate::backend::durable::test_mark_durable(d.path());
    crate::backend::durable::test_set_fail_dirs(true);
    let mut retry_safe = true;
    test_fail_renameat2(libc::EXDEV);
    let error = rename_path_with_retry(&source, &target, &ItemIdentity::inspect(&source).unwrap(), &mut retry_safe)
        .expect_err("an unconfirmed folder takes its copy back");
    crate::backend::durable::test_set_fail_dirs(false);
    crate::backend::durable::test_reset();
    assert_eq!(error.where_, "rename");
    assert!(retry_safe);
    assert_eq!(
        error.msg,
        RENAME_UNCONFIRMED,
        "nothing stays copied, so the error never says copied",
    );
    assert!(source.join("inside.txt").is_file(), "the whole source stays");
    assert!(!target.exists(), "the landed copy goes back so the tree is as before");
}
#[test]
fn a_failed_take_back_keeps_the_source_whole_and_answers_rename() {
    let d = TestDir::new("copyrenamekept");
    let source = d.dir("source");
    std::fs::write(source.join("inside.txt"), "body").unwrap();
    let target = d.join("target");
    d.assert_contains(&source);
    d.assert_contains(&target);
    crate::backend::durable::test_reset();
    crate::backend::durable::test_mark_durable(d.path());
    crate::backend::durable::test_set_fail_dirs(true);
    test_fail_take_back();
    let mut retry_safe = true;
    test_fail_renameat2(libc::EXDEV);
    let error = rename_path_with_retry(&source, &target, &ItemIdentity::inspect(&source).unwrap(), &mut retry_safe)
        .expect_err("an unconfirmed folder whose copy will not go back");
    crate::backend::durable::test_set_fail_dirs(false);
    crate::backend::durable::test_reset();
    assert!(!retry_safe);
    assert_eq!(
        error.where_,
        "rename",
        "the source is whole, so this is never rename-kept, whose sentence trusts the copy",
    );
    assert!(
        error.msg.starts_with(crate::backend::durable::DIR_UNCONFIRMED)
            && error
                .msg
                .ends_with("; the new copy could not be removed: test refused the take-back"),
        "{}",
        error.msg,
    );
    assert!(source.join("inside.txt").is_file(), "the source was never touched");
}
// A source already gone when its removal runs leaves the copy as the only whole name.
#[test]
fn a_source_that_no_longer_stats_keeps_the_copy_rather_than_taking_it_back() {
    let d = TestDir::new("copyrenamevanished");
    let to = d.file("target.txt", "body");
    let from = d.join("source.txt");
    let removal = crate::backend::copyfile::remove_moved(&from, None)
        .expect_err("a source that is not there cannot be removed");
    let mut retry_safe = true;
    let error = after_failed_removal(&from, &to, (None, Made::default()), removal, &mut retry_safe);
    assert!(!retry_safe);
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "body",
        "the only complete copy stays on disk",
    );
    assert_eq!(error.where_, KEPT, "a source that proves nothing keeps the copy");
}
// Run as a plain user and make the folder read-only after the copy lands.
#[test]
fn a_source_removed_partway_keeps_the_whole_copy_under_its_own_kind() {
    let d = TestDir::new("copyrenamepart");
    let (source, target) = (d.dir("source"), d.dir("target"));
    for root in [&source, &target] {
        std::fs::write(root.join("a.txt"), "a").unwrap();
        std::fs::create_dir(root.join("shut")).unwrap();
        std::fs::write(root.join("shut/b.txt"), "b").unwrap();
    }
    std::fs::set_permissions(source.join("shut"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut retry_safe = true;
    let published = crate::backend::undo::ItemIdentity::inspect(&target).unwrap();
    let error = remove_source(&source, &target, Source::Item, None, (Some(&published), Made::default()), &mut retry_safe)
        .expect_err("the shut folder keeps b.txt");
    std::fs::set_permissions(source.join("shut"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!retry_safe);
    assert_eq!(
        error.where_,
        KEPT,
        "a source that lost part of itself keeps the copy under its own kind: {}",
        error.msg,
    );
    assert!(
        !error.msg.contains(&target.to_string_lossy().to_string()),
        "the collision message pattern must never match the target path",
    );
    assert!(!source.join("a.txt").exists(), "the removal had begun");
    assert_eq!(std::fs::read_to_string(target.join("a.txt")).unwrap(), "a");
    assert_eq!(std::fs::read_to_string(target.join("shut/b.txt")).unwrap(), "b");
}
// A copy the destination shows short goes back before the source is touched.
#[test]
fn a_copy_shown_short_goes_back_and_the_source_stays() {
    let d = TestDir::new("copyrenameshort");
    let from = d.file("source.txt", "body");
    let to = d.file("target.txt", "bo");
    let mut retry_safe = true;
    let published = crate::backend::undo::ItemIdentity::inspect(&to).unwrap();
    let error = remove_source(&from, &to, Source::Item, None, (Some(&published), Made::default()), &mut retry_safe)
        .expect_err("a short copy never lets its source go");
    assert!(retry_safe);
    assert_eq!(
        (error.where_.as_str(), error.msg.as_str()),
        ("rename", crate::backend::copyfile::landed::FILE_UNCONFIRMED),
    );
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "body", "the source stays");
    assert!(!to.exists(), "the short copy went back");
}
