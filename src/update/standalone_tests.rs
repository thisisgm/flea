use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

fn installed(root: &TestDir) -> Install {
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let base = root.join("flea/versions/0.4.3/bin");
    make_tree(&base, 0o755).unwrap();
    fs::write(base.parent().unwrap().join(META), "sha256=old\n").unwrap();
    let program = base.join("flea");
    fs::write(&program, "").unwrap();
    symlink("versions/0.4.3", root.join("flea/current")).unwrap();
    Install::detect(&program).unwrap()
}

fn bundle(root: &TestDir, name: &str, reported: &str) -> fs::File {
    let source = root.dir(&format!("{name}/flea-0.4.4-linux-{ARCH}"));
    let path = source.join("flea");
    flea::executable_file::write(
        &path,
        format!("#!/bin/sh\nprintf '%s\\n' '{reported}'\n").as_bytes(),
        0o755,
    )
    .unwrap();
    fs::write(source.join("flea-gui"), b"gui").unwrap();
    fs::create_dir(source.join("tools")).unwrap();
    fs::write(source.join("tools/helper"), b"helper").unwrap();
    let archive = root.join(&format!("{name}.tar.gz"));
    assert!(Command::new("tar")
        .args(["--format=gnu", "-czf"])
        .arg(&archive)
        .arg("-C")
        .arg(source.parent().unwrap())
        .arg(source.file_name().unwrap())
        .status()
        .unwrap()
        .success());
    fs::File::open(archive).unwrap()
}

#[test]
fn update_standalone_swaps_current_after_smoke_and_retains_the_previous_version() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    installed
        .apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum")
        .unwrap();
    assert_eq!(
        fs::read_link(root.join("flea/current")).unwrap(),
        Path::new("versions/0.4.4")
    );
    assert!(root.join("flea/versions/0.4.3/bin/flea").is_file());
    assert!(root.join("flea/current/lib/flea/helper").is_file());
    assert!(Install::detect(&root.join("flea/versions/0.4.4/bin/flea")).is_some());
    assert!(installed
        .apply(bundle(&root, "stale", "0.4.4"), "0.4.4", "checksum")
        .is_err());
}

#[test]
fn update_standalone_smoke_failure_leaves_current_and_the_previous_version_intact() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    let error = installed
        .apply(bundle(&root, "bad", "0.3.0"), "0.4.4", "checksum")
        .unwrap_err();
    assert!(error.to_string().contains("expected version"));
    assert_eq!(
        installed.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
    assert!(!root.join("flea/versions/0.4.4").exists());
}

#[test]
fn update_standalone_never_follows_a_destination_version_symlink() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    symlink("0.4.3", root.join("flea/versions/0.4.4")).unwrap();
    assert!(installed
        .apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum")
        .is_err());
    assert_eq!(
        installed.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
}

#[test]
fn update_standalone_respects_the_installers_directory_lock() {
    let root = TestDir::new("update-standalone");
    let installed = installed(&root);
    let lock = fs::File::open(root.join("flea")).unwrap();
    assert!(crate::uistore::try_lock_exclusive(&lock).unwrap());
    let result = installed.apply(bundle(&root, "good", "0.4.4"), "0.4.4", "checksum");
    assert!(result
        .unwrap_err()
        .to_string()
        .contains("another standalone install"));
    assert_eq!(
        installed.current().unwrap(),
        root.join("flea/versions/0.4.3")
    );
}

#[test]
fn update_standalone_relaunch_closes_inherited_descriptors() {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    let root = TestDir::new("update-relaunch");
    let installed = installed(&root);
    let file = fs::File::open(root.file("open", "")).unwrap();
    // F_DUPFD leaves CLOEXEC clear so the cleanup must come from relaunch.
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 100) };
    assert!(fd >= 100);
    let inherited = unsafe { OwnedFd::from_raw_fd(fd) };
    root.executable(
        "flea/versions/0.4.3/bin/flea",
        format!("#!/bin/sh\n[ ! -e /proc/self/fd/{fd} ]\n").as_bytes(),
        0o755,
    );
    assert!(installed.relaunch().unwrap().wait().unwrap().success());
    drop(inherited);
}
