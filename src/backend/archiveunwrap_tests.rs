// Smart single-folder unwrap: avoids foo/foo nesting while keeping tarbombs, symlinks, and hidden roots wrapped.
use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::process::Command;

fn has_bsdtar(formats: &Formats) -> bool {
    !crate::backend::sandboxprobe::skipped() && formats.offers("tar")
}

fn pack_tar(archive: &Path, base: &Path, members: &[&str]) -> bool {
    let mut cmd = Command::new("bsdtar");
    cmd.args(["-a", "-c", "-f"])
        .arg(archive)
        .arg("-C")
        .arg(base)
        .args(members);
    cmd.status().map(|s| s.success()).unwrap_or(false)
}

#[test]
fn single_folder_same_name_unwraps_without_double_nesting() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-same");
    d.dir("src/photos");
    d.file("src/photos/a.txt", "sunset");
    let archive = d.join("photos.zip");
    if !pack_tar(&archive, &d.join("src"), &["photos"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("photos"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert!(out.verified);
    assert_eq!(out.landed, d.join("photos"));
    assert_eq!(
        std::fs::read_to_string(d.join("photos/a.txt")).unwrap(),
        "sunset"
    );
    assert!(!d.join("photos/photos").exists(), "no double nesting");
}

#[test]
fn single_folder_different_name_unwraps_to_inner_folder_name() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-diff");
    d.dir("src/project");
    d.file("src/project/a.txt", "code");
    let archive = d.join("dl.tar");
    if !pack_tar(&archive, &d.join("src"), &["project"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("dl"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("project"));
    assert_eq!(
        std::fs::read_to_string(d.join("project/a.txt")).unwrap(),
        "code"
    );
    assert!(!d.join("dl").exists());
}

#[test]
fn multi_entry_archive_stays_wrapped_in_extract_dir() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-multi");
    d.dir("src");
    d.file("src/a.txt", "one");
    d.file("src/b.txt", "two");
    let archive = d.join("bundle.tar");
    if !pack_tar(&archive, &d.join("src"), &["a.txt", "b.txt"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("bundle"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("bundle"));
    assert_eq!(
        std::fs::read_to_string(d.join("bundle/a.txt")).unwrap(),
        "one"
    );
    assert_eq!(
        std::fs::read_to_string(d.join("bundle/b.txt")).unwrap(),
        "two"
    );
}

#[test]
fn single_loose_file_stays_wrapped_in_extract_dir() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-loose");
    d.dir("src");
    d.file("src/readme.txt", "hello");
    let archive = d.join("notes.tar");
    if !pack_tar(&archive, &d.join("src"), &["readme.txt"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("notes"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("notes"));
    assert_eq!(
        std::fs::read_to_string(d.join("notes/readme.txt")).unwrap(),
        "hello"
    );
    assert!(!d.join("readme.txt").exists());
}

#[test]
fn single_symlink_to_dir_at_root_is_not_unwrapped() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-symlink");
    let target = d.dir("outside");
    let src = d.dir("src");
    symlink(&target, src.join("sneaky")).unwrap();
    let archive = d.join("link.tar");
    if !pack_tar(&archive, &src, &["sneaky"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("link"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("link"));
    assert!(d
        .join("link/sneaky")
        .symlink_metadata()
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(d.join("sneaky").symlink_metadata().is_err());
}

#[test]
fn single_hidden_directory_at_root_is_not_unwrapped() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-hidden");
    d.dir("src/.secret");
    d.file("src/.secret/key.txt", "hidden");
    let archive = d.join("hidden.tar");
    if !pack_tar(&archive, &d.join("src"), &[".secret"]) {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("hidden"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("hidden"));
    assert_eq!(
        std::fs::read_to_string(d.join("hidden/.secret/key.txt")).unwrap(),
        "hidden"
    );
    assert!(!d.join(".secret").exists());
}

#[test]
fn collision_on_unwrap_steps_to_copy_name_without_overwriting() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-collision");
    d.dir("src/project");
    d.file("src/project/a.txt", "fresh");
    let archive = d.join("dl.tar");
    if !pack_tar(&archive, &d.join("src"), &["project"]) {
        return;
    }
    d.dir("project");
    d.file("project/existing.txt", "keep");
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("dl"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("extracts");
    assert_eq!(out.landed, d.join("project copy"));
    assert_eq!(
        std::fs::read_to_string(d.join("project/existing.txt")).unwrap(),
        "keep"
    );
    assert_eq!(
        std::fs::read_to_string(d.join("project copy/a.txt")).unwrap(),
        "fresh"
    );
}

#[test]
fn inner_dir_named_like_archive_file_is_not_unwrapped() {
    let d = TestDir::new("unwrap-same-as-archive");
    let staged = d.dir("staged");
    std::fs::create_dir(staged.join("pack.tar")).unwrap();
    let archive = d.join("pack.tar");
    assert_eq!(
        freename::unwrap_single_dir(&staged, &archive, d.path()),
        None
    );
}

#[test]
fn read_only_single_dir_stays_wrapped_and_leaves_no_work_dir() {
    let formats = Formats::from_tools(true, false);
    if !has_bsdtar(&formats) {
        return;
    }
    let d = TestDir::new("unwrap-readonly");
    let ro_src = d.dir("src/locked");
    d.file("src/locked/a.txt", "secret");
    std::fs::set_permissions(&ro_src, std::fs::Permissions::from_mode(0o555)).unwrap();
    let archive = d.join("ro.tar");
    let packed = pack_tar(&archive, &d.join("src"), &["locked"]);
    let _ = std::fs::set_permissions(&ro_src, std::fs::Permissions::from_mode(0o755));
    if !packed {
        return;
    }
    let out = extract_reporting(
        &formats,
        &archive,
        &d.join("ro"),
        &AtomicBool::new(false),
        None,
        None,
    )
    .expect("read-only root dir extracts cleanly");
    assert!(out.verified);
    assert_eq!(out.landed, d.join("ro"));
    assert_eq!(out.left, None);
    assert_eq!(
        std::fs::read_to_string(d.join("ro/locked/a.txt")).unwrap(),
        "secret"
    );
    assert!(!d.join("locked").exists());
    let leftover: Vec<_> = std::fs::read_dir(d.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".flea-work-"))
        .collect();
    assert!(leftover.is_empty(), "leftover work dirs: {leftover:?}");
    let _ = std::fs::set_permissions(d.join("ro/locked"), std::fs::Permissions::from_mode(0o755));
}
