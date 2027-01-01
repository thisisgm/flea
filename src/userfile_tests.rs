use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn replace_file_writes_through_a_symlink_and_keeps_the_mode() {
    let d = TestDir::new("replace");
    let real = d.file("real.conf", "old\n");
    fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).expect("mode");
    let link = d.join("link.conf");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    replace_file(&link, "new\n").expect("replace");
    assert!(fs::symlink_metadata(&link).expect("link").file_type().is_symlink());
    assert_eq!(fs::read_to_string(&real).expect("real"), "new\n");
    assert_eq!(fs::metadata(&real).expect("real").permissions().mode() & 0o777, 0o600);
    // ls -A: the sandbox holds its marker, the file and the link, and no temp file.
    assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 3);
}

#[test]
fn replace_file_leaves_the_original_alone_when_it_cannot_write() {
    let d = TestDir::new("replace-missing");
    assert!(replace_file(&d.join("absent.conf"), "x").is_err());
    assert_eq!(fs::read_dir(d.path()).expect("dir").count(), 1);
}

// A getter over named values, so a test reads variables the real environment does not hold.
fn named(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> + use<> {
    let owned: Vec<(String, String)> = pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect();
    move |name| owned.iter().find(|(key, _)| key == name).map(|(_, value)| std::ffi::OsString::from(value))
}

#[test]
fn config_home_reads_a_non_empty_xdg_config_home_and_falls_back_to_home() {
    let set = named(&[("XDG_CONFIG_HOME", "/tmp/flea-test-xdg"), ("HOME", "/flea-test/home")]);
    assert_eq!(config_home_from(&set).expect("set"), PathBuf::from("/tmp/flea-test-xdg"));
    let empty = named(&[("XDG_CONFIG_HOME", ""), ("HOME", "/flea-test/home")]);
    assert_eq!(config_home_from(&empty).expect("fallback"), PathBuf::from("/flea-test/home/.config"));
    assert!(config_home_from(&named(&[])).is_err(), "no HOME and no XDG_CONFIG_HOME names no directory");
}

// A directory only one of the two install proofs searched is what put them out of step about one package.
#[test]
fn both_install_proofs_read_one_xdg_ladder() {
    let both = named(&[("XDG_DATA_HOME", "/flea-test/data-home"), ("XDG_DATA_DIRS", "/flea-test/only"), ("HOME", "/flea-test/home")]);
    assert_eq!(
        data_dirs_from(&both),
        vec![PathBuf::from("/flea-test/data-home"), PathBuf::from("/flea-test/only")]
    );
    // The first rung is its own function, because the D-Bus claim writes into exactly that one.
    assert_eq!(data_home_from(&both).expect("set"), PathBuf::from("/flea-test/data-home"));
    let no_home = named(&[("XDG_DATA_HOME", ""), ("XDG_DATA_DIRS", "/flea-test/only"), ("HOME", "/flea-test/home")]);
    assert_eq!(data_home_from(&no_home).expect("fallback"), PathBuf::from("/flea-test/home/.local/share"));
    assert_eq!(data_dirs_from(&no_home)[0], PathBuf::from("/flea-test/home/.local/share"));
    // An empty variable is unset, and the default is where pacman puts the package's files.
    let default_dirs = named(&[("XDG_DATA_HOME", "/flea-test/data-home"), ("XDG_DATA_DIRS", "")]);
    assert_eq!(
        data_dirs_from(&default_dirs),
        vec![
            PathBuf::from("/flea-test/data-home"),
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ]
    );

    // The ladder is the half that diverged; this is the join and the find on top of it.
    let d = TestDir::new("data-file");
    let share = d.dir("share/applications");
    fs::write(share.join("flea.test"), "").expect("entry");
    let (absent, dirs) = (d.join("absent").display().to_string(), d.join("share").display().to_string());
    let found = named(&[("XDG_DATA_HOME", &absent), ("XDG_DATA_DIRS", &dirs)]);
    assert_eq!(data_file_from(&found, "applications/flea.test"), Some(share.join("flea.test")));
    assert_eq!(data_file_from(&found, "applications/flea.missing"), None);
}

// Loop 5: an empty or relative HOME used to put the cache in the working folder, and no HOME at all in bare /tmp.
#[test]
fn the_cache_base_is_absolute_or_a_folder_only_this_user_can_enter() {
    assert_eq!(cache_home_from(&named(&[("XDG_CACHE_HOME", "/flea-test/cache"), ("HOME", "/flea-test/home")])), Some(PathBuf::from("/flea-test/cache")));
    for unset in ["", "relative/cache"] {
        assert_eq!(cache_home_from(&named(&[("XDG_CACHE_HOME", unset), ("HOME", "/flea-test/home")])), Some(PathBuf::from("/flea-test/home/.cache")));
        assert_eq!(cache_home_from(&named(&[("HOME", unset)])), None);
    }
    let d = TestDir::new("cache-private");
    let made = private_temp(d.path());
    assert_eq!(fs::metadata(&made).expect("made").permissions().mode() & 0o777, 0o700);
    assert_eq!(private_temp(d.path()), made, "the same folder serves the next start");
    // What another user could leave under the name first: a folder open to others, or a link to one.
    fs::set_permissions(&made, fs::Permissions::from_mode(0o777)).expect("mode");
    assert_eq!(private_temp(d.path()), PathBuf::from(NO_CACHE));
    let other = d.dir("other");
    fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).expect("mode");
    let planted = d.dir("planted");
    std::os::unix::fs::symlink(&other, planted.join(made.file_name().expect("name"))).expect("symlink");
    assert_eq!(private_temp(&planted), PathBuf::from(NO_CACHE));
}

#[test]
fn versioned_create_and_replace_detect_conflicts_and_track_published_version() {
    let d = TestDir::new("versioned-ops");
    let path = d.join("sub/mimeapps.list");
    let v1 = create_file_versioned(&path, "first\n").expect("create");
    let (_, _, read_v1) = read_text_versioned(&path, 1024).expect("read v1");
    assert_eq!(v1, read_v1);
    let exists_err = create_file_versioned(&path, "second\n").expect_err("already exists");
    assert!(exists_err.is_conflict());
    assert_eq!(fs::read_to_string(&path).expect("still first"), "first\n");

    let v2 = replace_file_versioned(&path, &v1, "second\n", Some(0o600)).expect("replace");
    let (_, mode2, read_v2) = read_text_versioned(&path, 1024).expect("read v2");
    assert_eq!(v2, read_v2);
    assert_eq!(mode2 & 0o777, 0o600);
    let stale_err = replace_file_versioned(&path, &v1, "stale\n", Some(0o644)).expect_err("stale");
    assert!(stale_err.is_conflict());
    assert_eq!(fs::read_to_string(&path).expect("still second"), "second\n");
    assert_eq!(fs::metadata(&path).expect("meta").permissions().mode() & 0o777, 0o600);

    // Concurrent in-place mode change is also detected as a conflict.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("chmod");
    let mode_err = replace_file_versioned(&path, &v2, "stale2\n", Some(0o600)).expect_err("mode changed");
    assert!(mode_err.is_conflict());
    assert_eq!(fs::metadata(&path).expect("meta2").permissions().mode() & 0o777, 0o640);
    assert!(matches!(read_text_versioned(&path, 3), Err(ReadTextError::TooLarge(3))));
}

#[test]
fn replace_and_create_preserve_non_utf8_parent_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let d = TestDir::new("non-utf8-parent");
    let parent = d.path().join(OsStr::from_bytes(b"cfg-\xff-dir"));
    let target = parent.join("mimeapps.list");
    let v1 = create_file_versioned(&target, "initial\n").expect("create in non-utf8 parent");
    assert_eq!(fs::read_to_string(&target).expect("read initial"), "initial\n");
    assert_eq!(fs::read_dir(&parent).expect("dir after create").count(), 1);

    let v2 = replace_file_versioned(&target, &v1, "updated\n", Some(0o600))
        .expect("versioned replace in non-utf8 parent");
    assert_eq!(fs::read_to_string(&target).expect("read updated"), "updated\n");
    assert_eq!(v2.mode & 0o777, 0o600);
    assert_eq!(fs::metadata(&target).expect("meta updated").permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read_dir(&parent).expect("dir after versioned replace").count(), 1);

    replace_file(&target, "plain\n").expect("replace_file in non-utf8 parent");
    assert_eq!(fs::read_to_string(&target).expect("read plain"), "plain\n");
    assert_eq!(fs::metadata(&target).expect("meta plain").permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read_dir(&parent).expect("dir after replace_file").count(), 1);
}

#[test]
fn create_file_versioned_publishes_atomically_and_cleans_temp_on_conflict() {
    let d = TestDir::new("atomic-create");
    let dir = d.dir("clean");
    let target = dir.join("mimeapps.list");
    let body = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n";

    let ver = create_file_versioned(&target, body).expect("atomic absent create");
    assert_eq!(fs::read_to_string(&target).expect("read published"), body);
    let meta = fs::metadata(&target).expect("published meta");
    let disk_mode = meta.permissions().mode() & 0o777;
    assert_eq!(ver.mode & 0o777, disk_mode);
    assert_eq!(disk_mode & 0o600, 0o600);
    assert_eq!(disk_mode & 0o133, 0);
    let (_, _, read_ver) = read_text_versioned(&target, 1024).expect("read version");
    assert_eq!(ver, read_ver);
    assert_eq!(fs::read_dir(&dir).expect("no stray temp files").count(), 1);

    // Existing destination: returns Conflict, leaves original untouched, and removes temp file.
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).expect("mode 0600");
    let before_ino = fs::metadata(&target).expect("before meta").ino();
    let err = create_file_versioned(&target, "overwrite\n").expect_err("existing must conflict");
    assert!(err.is_conflict(), "{err:?}");
    let after_meta = fs::metadata(&target).expect("after meta");
    assert_eq!(after_meta.ino(), before_ino);
    assert_eq!(after_meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(fs::read_to_string(&target).expect("unchanged body"), body);
    assert_eq!(fs::read_dir(&dir).expect("temp cleaned on conflict").count(), 1);

    // Dangling symlink at destination: also conflicts without creating target or leaving temp files.
    let link_dir = d.dir("dangling");
    let link_path = link_dir.join("mimeapps.list");
    let missing_target = link_dir.join("does-not-exist");
    std::os::unix::fs::symlink(&missing_target, &link_path).expect("dangling symlink");
    let link_err = create_file_versioned(&link_path, "payload\n").expect_err("dangling conflict");
    assert!(link_err.is_conflict(), "{link_err:?}");
    assert!(!missing_target.exists());
    assert!(fs::symlink_metadata(&link_path).expect("link kept").file_type().is_symlink());
    assert_eq!(fs::read_dir(&link_dir).expect("no temp in link_dir").count(), 1);
}
