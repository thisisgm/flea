use super::*;
use crate::backend::renamecompat::{
    test_fail_plain_rename, test_fail_target_stat, test_force_fallback, test_rename_mount,
};

// Two files and a subfolder holding a third, the shape a folder move must carry whole.
fn small_tree(d: &TestDir) -> std::path::PathBuf {
    let src = d.dir("tree");
    std::fs::write(src.join("a.txt"), "alpha").unwrap();
    std::fs::write(src.join("b.txt"), "beta").unwrap();
    std::fs::create_dir(src.join("sub")).unwrap();
    std::fs::write(src.join("sub/c.txt"), "gamma").unwrap();
    src
}

fn assert_small_tree(root: &Path) {
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "alpha"
    );
    assert_eq!(std::fs::read_to_string(root.join("b.txt")).unwrap(), "beta");
    assert_eq!(
        std::fs::read_to_string(root.join("sub/c.txt")).unwrap(),
        "gamma"
    );
}

#[test]
fn a_directory_move_copies_after_rclone_rejects_the_plain_rename() {
    test_rename_mount(Some("fuse.rclone"));
    for code in [libc::EINVAL, libc::ENOSYS, libc::EOPNOTSUPP, libc::EXDEV] {
        let d = TestDir::new("movefusefallback");
        let src = small_tree(&d);
        let dst = d.join("moved");
        let flag = AtomicBool::new(false);
        let mut seen = Vec::new();
        let mut sink = |done: u64, total: u64| seen.push((done, total));

        test_force_fallback(true);
        test_fail_plain_rename(code);
        move_any(&src, &dst, &mut quiet(&flag, &mut sink))
            .unwrap_or_else(|error| panic!("plain rename errno {code}: {}", error.msg));

        assert!(
            !seen.is_empty(),
            "the copy reports its bytes to the transfer's progress"
        );
        assert!(
            !src.exists(),
            "the source goes only once the destination is whole"
        );
        assert_small_tree(&dst);
    }
    test_rename_mount(None);
}

#[test]
fn a_directory_move_refuses_to_copy_after_destination_lookup_fails() {
    test_rename_mount(Some("fuse.rclone"));
    for code in [libc::EOPNOTSUPP, libc::EINVAL, libc::ENOSYS, libc::EXDEV] {
        let d = TestDir::new("movefuse-stat");
        let src = small_tree(&d);
        let dst = d.join("moved");
        let flag = AtomicBool::new(false);
        let mut sink = |_: u64, _: u64| panic!("lookup errno {code} must stop the move");

        test_force_fallback(true);
        test_fail_target_stat(code);
        let error = move_any(&src, &dst, &mut quiet(&flag, &mut sink))
            .expect_err("destination lookup must stop the move");

        assert_eq!(error.where_, "rename");
        assert_eq!(
            error.msg,
            crate::error::io_message(&std::io::Error::from_raw_os_error(code))
        );
        assert_small_tree(&src);
        assert_eq!(
            dst.symlink_metadata().unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }
    test_rename_mount(None);
}

// The fallback keeps no-clobber: an existing destination refuses and both trees stay untouched.
#[test]
fn a_fallback_directory_move_onto_an_existing_name_refuses_and_keeps_both_trees() {
    let d = TestDir::new("movefuseclobber");
    let src = small_tree(&d);
    let dst = d.dir("taken");
    std::fs::write(dst.join("keep.txt"), "keep").unwrap();
    d.assert_contains(&src);
    d.assert_contains(&dst);
    let flag = AtomicBool::new(false);
    let mut sink = |_: u64, _: u64| {};
    test_rename_mount(Some("fuse.rclone"));
    test_force_fallback(true);
    let error = move_any(&src, &dst, &mut quiet(&flag, &mut sink))
        .expect_err("the fallback must refuse a taken name");
    test_rename_mount(None);
    assert_eq!(error.msg, "already exists");
    assert_eq!(error.where_, "rename");
    assert_small_tree(&src);
    assert_eq!(
        std::fs::read_to_string(dst.join("keep.txt")).unwrap(),
        "keep"
    );
    assert!(
        dst.join("a.txt").symlink_metadata().is_err(),
        "nothing of the source lands under the taken name"
    );
}
