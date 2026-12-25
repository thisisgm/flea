use super::*;
use crate::backend::testdir::TestDir;

fn dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn fallback_link_eperm_with_raced_target_refuses_file_and_symlink() {
    let d = TestDir::new("noreplace-eperm-raced");
    let dir = d.dir("work");
    let (from, to) = (dir.join("old.txt"), dir.join("new.txt"));
    std::fs::write(&from, "old").unwrap();
    let raced = to.clone();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    test_before_fallback_link(Some(Box::new(move || std::fs::write(&raced, "saved").unwrap())));
    let err = rename_noreplace(&from, &to).expect_err("raced file EPERM must refuse");
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "saved");
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "old");
    assert_eq!(dir_names(&dir), vec!["new.txt", "old.txt"]);

    let (link, dest) = (dir.join("link"), dir.join("dest"));
    std::os::unix::fs::symlink("missing-target", &link).unwrap();
    let raced_dest = dest.clone();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    test_before_fallback_link(Some(Box::new(move || std::fs::write(&raced_dest, "kept").unwrap())));
    let err = rename_noreplace(&link, &dest).expect_err("raced symlink EPERM must refuse");
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "kept");
    assert_eq!(dir_names(&dir), vec!["dest", "link", "new.txt", "old.txt"]);

    let free = dir.join("moved-link");
    test_force_fallback(true);
    rename_noreplace(&link, &free).expect("dangling symlink moves via hard_link");
    assert_eq!(std::fs::read_link(&free).unwrap(), Path::new("missing-target"));
}

#[test]
fn fallback_link_eperm_with_probe_success_returns_eexist_and_removes_probe() {
    let d = TestDir::new("noreplace-eperm-probe-ok");
    let dir = d.dir("work");
    let (from, to) = (dir.join("old.txt"), dir.join("new.txt"));
    std::fs::write(&from, "old").unwrap();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    let err = rename_noreplace(&from, &to).expect_err("probe success must refuse as EEXIST");
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert!(!to.exists(), "plain rename must not run when mount supports hard links");
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "old");
    assert_eq!(dir_names(&dir), vec!["old.txt"], "probe link must be removed");

    let (link, dest) = (dir.join("dangling"), dir.join("dest-link"));
    std::os::unix::fs::symlink("nowhere", &link).unwrap();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    let err = rename_noreplace(&link, &dest).expect_err("symlink probe success must refuse");
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert!(dest.symlink_metadata().is_err());
    assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("nowhere"));
    assert_eq!(dir_names(&dir), vec!["dangling", "old.txt"]);
}

#[test]
fn fallback_link_eperm_with_probe_eperm_falls_through_to_plain_rename() {
    use std::os::unix::fs::MetadataExt;
    let d = TestDir::new("noreplace-eperm-probe-eperm");
    let dir = d.dir("work");
    let (from, to) = (dir.join("src.txt"), dir.join("dst.txt"));
    std::fs::write(&from, "payload").unwrap();
    let inode = from.metadata().unwrap().ino();
    test_rename_mount(Some("fuse.rclone"));
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    test_fail_hard_link_probe(Some(EPERM));
    rename_path(&from, &to).expect("linkless mount EPERM must fall through to plain rename");
    test_fail_hard_link_probe(None);
    test_rename_mount(None);
    assert!(!from.exists());
    assert_eq!(std::fs::read_to_string(&to).unwrap(), "payload");
    assert_eq!(to.metadata().unwrap().ino(), inode, "moved in place without copying");
    assert_eq!(dir_names(&dir), vec!["dst.txt"]);
}

#[test]
fn fallback_link_eperm_with_probe_eacces_refuses_without_plain_rename() {
    let d = TestDir::new("noreplace-eperm-probe-eacces");
    let dir = d.dir("work");
    let (from, to) = (dir.join("src.txt"), dir.join("dst.txt"));
    std::fs::write(&from, "payload").unwrap();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    test_fail_hard_link_probe(Some(libc::EACCES));
    let err = rename_noreplace(&from, &to).expect_err("probe EACCES must refuse conservatively");
    test_fail_hard_link_probe(None);
    assert_eq!(err.raw_os_error(), Some(EPERM));
    assert!(!to.exists(), "plain rename must not run after inconclusive probe");
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "payload");
    assert_eq!(dir_names(&dir), vec!["src.txt"]);
}

#[test]
fn fallback_link_eperm_probe_retries_past_probe_name_collision() {
    let d = TestDir::new("noreplace-eperm-probe-retry");
    let dir = d.dir("work");
    let (from, to) = (dir.join("src.txt"), dir.join("dst.txt"));
    std::fs::write(&from, "payload").unwrap();
    test_force_fallback(true);
    test_fail_hard_link(Some(EPERM));
    test_fail_hard_link_probe(Some(EEXIST));
    let err = rename_noreplace(&from, &to).expect_err("retried probe success must return EEXIST");
    test_fail_hard_link_probe(None);
    assert_eq!(err.raw_os_error(), Some(EEXIST));
    assert!(!to.exists());
    assert_eq!(std::fs::read_to_string(&from).unwrap(), "payload");
    assert_eq!(dir_names(&dir), vec!["src.txt"]);
}
