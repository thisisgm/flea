use super::{
    super::{mode_of, scan},
    *,
};
use crate::backend::testdir::TestDir;
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn reads_files_and_marks_directories() {
    let d = TestDir::new("scan-basic");
    d.file("a.txt", "");
    d.dir("sub");

    let (l, _) = scan(d.path().to_str().unwrap(), false).unwrap();
    assert_eq!(l.len(), 2);

    let mut seen_file = false;
    let mut seen_dir = false;
    for i in 0..l.len() {
        if l.name(i) == "a.txt" && !l.is_dir(i) {
            seen_file = true;
        }
        if l.name(i) == "sub" && l.is_dir(i) {
            seen_dir = true;
        }
    }
    assert!(seen_file, "expected a.txt as a file");
    assert!(seen_dir, "expected sub as a directory");
}

#[test]
fn an_empty_directory_yields_an_empty_listing() {
    let d = TestDir::new("scan-empty");
    let empty = d.dir("empty");
    let (l, _) = scan(empty.to_str().unwrap(), false).unwrap();
    assert_eq!(l.len(), 0);
}

#[test]
fn a_missing_directory_is_an_error_naming_the_path() {
    let d = TestDir::new("scan-missing");
    let missing = d.join("missing");
    let path = missing.to_str().unwrap();
    let e = scan(path, false).unwrap_err();
    assert_eq!(e.where_, "scan");
    assert_eq!(e.path, path);
    assert!(!e.msg.is_empty());
}

#[test]
fn a_directory_that_cannot_be_listed_still_answers_its_own_mode() {
    let d = TestDir::new("scan-mode");
    let locked = d.dir("locked");
    // Write and enter, never read: opendir is refused while stat still answers.
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o300)).unwrap();

    let listed = scan(locked.to_str().unwrap(), false);
    let mode = mode_of(locked.to_str().unwrap());
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();

    assert!(
        listed.is_err(),
        "a directory with no read bit cannot be listed"
    );
    assert_eq!(
        mode & 0o777,
        0o300,
        "the stat answered the permission bits, got {:o}",
        mode
    );
    assert_eq!(
        mode & 0o170000,
        0o040000,
        "and the file-type bits say directory, got {:o}",
        mode
    );
}

#[test]
fn a_path_that_cannot_be_stat_at_all_answers_zero() {
    let d = TestDir::new("scan-missing-mode");
    assert_eq!(mode_of(d.join("missing").to_str().unwrap()), 0);
}

#[test]
fn a_local_scan_makes_no_statfs_call() {
    let d = TestDir::new("scan-no-statfs");
    d.file("a.txt", "");
    crate::backend::fsinfo::test_reset_statfs();
    let (l, _) = scan(d.path().to_str().unwrap(), false).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(
        crate::backend::fsinfo::statfs_calls(),
        0,
        "the fsinfo answer never blocks a listing, so scan makes no statfs call"
    );
}

#[test]
fn a_mid_read_error_fails_rather_than_a_short_success() {
    // Sample input: errno 5 answers Err, errno 0 answers Ok; scan_raw returns exactly this.
    assert!(
        finish_raw(5, "d").is_err(),
        "EIO mid-readdir must fail, never a short listing as success"
    );
    assert!(
        finish_raw(0, "d").is_ok(),
        "a clean end of readdir is success"
    );
}

#[test]
fn an_unknown_type_stays_a_dir_so_a_folder_is_never_a_file() {
    assert_eq!(
        dir_from_dtype(DT_UNKNOWN),
        (true, false),
        "DT_UNKNOWN defaults to dir"
    );
    assert_eq!(dir_from_dtype(DT_DIR), (true, false));
    assert_eq!(dir_from_dtype(DT_LNK), (false, true));
    assert_eq!(
        dir_from_dtype(8),
        (false, false),
        "a regular d_type stays a file"
    );
}

#[test]
fn a_typeless_file_resolves_before_any_order_is_built() {
    // Sample input: dtype 0 with a regular mode answers file, with a dir mode answers dir.
    assert_eq!(
        dir_from_dtype_resolved(DT_UNKNOWN, Some(0o100644)),
        (false, false),
        "a typeless regular file is not a folder"
    );
    assert_eq!(
        dir_from_dtype_resolved(DT_UNKNOWN, Some(0o040755)),
        (true, false),
        "a typeless folder stays one"
    );
    assert_eq!(
        dir_from_dtype_resolved(DT_UNKNOWN, Some(0o120777)),
        (false, true),
        "a typeless link stays one"
    );
    assert_eq!(
        dir_from_dtype_resolved(DT_UNKNOWN, None),
        (true, false),
        "an unstattable entry keeps the dir default"
    );
    assert_eq!(
        dir_from_dtype_resolved(DT_DIR, Some(0o100644)),
        (true, false),
        "a typed dir never consults the mode"
    );
}

#[test]
fn a_typeless_entry_stats_on_the_open_dir_fd() {
    // Sample input: real file and dir under one open fd answer their modes, vanished answers None.
    let d = TestDir::new("scan-typeless-fd");
    d.file("f.txt", "x");
    d.dir("sub");
    let c = CString::new(d.path().to_str().unwrap()).unwrap();
    let dir = unsafe { opendir(c.as_ptr()) };
    assert!(!dir.is_null(), "fixture must open");
    let fd = unsafe { dirfd(dir) };
    assert!(fd >= 0, "an open dir has a descriptor");
    let file_mode = stat_mode_at(fd, b"f.txt");
    let dir_mode = stat_mode_at(fd, b"sub");
    let gone_mode = stat_mode_at(fd, b"never-here.txt");
    unsafe { closedir(dir) };
    assert_eq!(
        file_mode.map(|m| m & S_IFMT),
        Some(0o100000),
        "a file stats as a regular file"
    );
    assert_eq!(
        dir_mode.map(|m| m & S_IFMT),
        Some(S_IFDIR),
        "a folder stats as a directory"
    );
    assert_eq!(gone_mode, None, "a vanished name stats as nothing");
    assert_eq!(
        stat_mode_at(-1, b"f.txt"),
        None,
        "a dead descriptor stats as nothing"
    );
}

#[test]
fn a_dotfile_is_skipped_by_default_and_listed_when_hidden_is_true() {
    let d = TestDir::new("scan-hidden");
    let listing = d.dir("listing");
    d.file("listing/.dotfile", "");
    d.dir("listing/.dotdir");
    d.file("listing/plain.txt", "");

    let (visible, _) = scan(listing.to_str().unwrap(), false).unwrap();
    assert_eq!(visible.len(), 1);
    assert_eq!(visible.name(0), "plain.txt");

    let (all, _) = scan(listing.to_str().unwrap(), true).unwrap();
    assert_eq!(all.len(), 3);
    let mut names: Vec<&str> = (0..all.len()).map(|i| all.name(i)).collect();
    names.sort();
    assert_eq!(names, [".dotdir", ".dotfile", "plain.txt"]);
}
