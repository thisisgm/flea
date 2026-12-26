use super::*;
use crate::backend::testdir::TestDir;

const NAS: &str = "smb://192.168.21.25/isos/flea-b036-nas-1790537810/fix-10k";

#[test]
fn a_regular_row_parses_with_size_and_mtime() {
    let row = parse_line(
        &format!(
            "{}/file-00001.txt\t10\t(regular)\ttime::modified=1790537811",
            NAS
        ),
        false,
    )
    .unwrap()
    .expect("regular row");
    assert_eq!(row.name, "file-00001.txt");
    assert_eq!((row.size, row.mtime), (10, 1790537811));
    assert!(!row.is_dir && !row.is_symlink);
    assert!(row.target.is_empty());
    assert_eq!(
        row.unix_mode, None,
        "no unix::mode key means the SMB fallback stays"
    );
    assert_eq!(mode_for(row.kind), 0o100700);
}

#[test]
fn a_directory_row_parses_with_its_mode() {
    let row = parse_line(
        &format!("{}/sub\t4096\t(directory)\ttime::modified=1790537811", NAS),
        false,
    )
    .unwrap()
    .expect("directory row");
    assert_eq!(row.name, "sub");
    assert!(row.is_dir);
    assert_eq!(mode_for(row.kind), 0o40700);
}

#[test]
fn a_symlink_row_carries_its_target() {
    let row = parse_line(
        &format!("{}/link1\t5\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=a.txt time::modified=1790537811", NAS),
        false,
    )
    .unwrap()
    .expect("symlink row");
    assert_eq!((row.name.as_str(), row.target.as_str()), ("link1", "a.txt"));
    assert!(row.is_symlink && !row.is_dir);
    assert_eq!(mode_for(row.kind), 0o120777);
}

#[test]
fn a_percent_encoded_space_decodes_and_a_tab_round_trips() {
    let row = parse_line(
        &format!("{}/sp%20ace.txt\t0\t(regular)\ttime::modified=1", NAS),
        false,
    )
    .unwrap()
    .expect("space row");
    assert_eq!(row.name, "sp ace.txt");
    let row = parse_line(
        &format!("{}/tab%09name.txt\t1\t(regular)\ttime::modified=1", NAS),
        false,
    )
    .unwrap()
    .expect("tab row");
    assert_eq!(row.name, "tab\tname.txt");
    let row = parse_line(
        &format!("{}/new%0Aline.txt\t1\t(regular)\ttime::modified=1", NAS),
        false,
    )
    .unwrap()
    .expect("newline row");
    assert_eq!(row.name, "new\nline.txt");
}

#[test]
fn a_non_utf8_escape_is_lossy_rather_than_a_failure() {
    let row = parse_line(
        &format!("{}/bad-%FF-name\t0\t(regular)\ttime::modified=1", NAS),
        false,
    )
    .unwrap()
    .expect("non-utf8 row");
    assert!(
        row.name.contains('\u{FFFD}'),
        "expected a replacement char, got {:?}",
        row.name
    );
}

#[test]
fn a_hidden_name_is_dropped_unless_hidden_is_true() {
    let line = format!("{}/.hidden\t0\t(regular)\ttime::modified=1", NAS);
    assert!(parse_line(&line, false).unwrap().is_none());
    assert_eq!(
        parse_line(&line, true).unwrap().expect("hidden kept").name,
        ".hidden"
    );
}

#[test]
fn garbage_is_a_parse_error_that_falls_back() {
    for line in [
        "",
        "garbage",
        "a\tb",
        "smb://h/f\tnotnum\t(regular)\ttime::modified=1",
        "smb://h/f\t1\t(bogus)\ttime::modified=1",
        "smb://h/f\t1\t(regular)\ttime::modified=notnum",
    ] {
        assert!(
            parse_line(line, false).is_err(),
            "expected an error for {:?}",
            line
        );
    }
}

#[test]
fn a_symlink_target_cannot_spoof_mtime_or_mode() {
    let row = parse_line(
        &format!("{}/l\t5\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=x time::modified=5 unix::mode=16877 time::modified=7 unix::mode=41471", NAS),
        false,
    )
    .unwrap()
    .expect("spoof row");
    assert_eq!(row.target, "x time::modified=5 unix::mode=16877");
    assert_eq!(row.mtime, 7);
    assert_eq!(row.unix_mode, Some(41471));
}

#[test]
fn a_cached_symlink_to_a_folder_reports_target_is_dir() {
    use std::os::unix::fs::symlink;
    let d = TestDir::new("gvfs-linkdir");
    std::fs::create_dir(d.join("realdir")).unwrap();
    symlink("realdir", d.join("linkdir")).unwrap();
    symlink("nowhere", d.join("broken")).unwrap();
    let text = "smb://h/share/realdir\t4096\t(directory)\ttime::modified=100 unix::mode=16832\nsmb://h/share/linkdir\t6\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=realdir time::modified=100 unix::mode=41471\nsmb://h/share/broken\t6\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=nowhere time::modified=100 unix::mode=41471\n";
    let l = build_listing(text, false, d.path().to_str().unwrap()).unwrap();
    let (metas, _) = crate::backend::meta::stat_range(d.path(), &l, 0, 3);
    assert!(
        !metas[0].target_is_dir,
        "a real directory carries d itself, not the symlink flag"
    );
    assert!(
        metas[1].target_is_dir,
        "a cached symlink to a folder must draw the folder icon"
    );
    assert!(
        !metas[2].target_is_dir,
        "a broken cached link resolves to nothing"
    );
    assert_eq!(
        metas[1].mtime, 100,
        "the gio mtime, never the local link's own, so the cache branch answered"
    );
}

#[test]
fn ten_thousand_rows_build_a_compact_store_with_no_slack() {
    use std::fmt::Write as _;
    let d = TestDir::new("gvfs-compact-10k");
    let mut text = String::with_capacity(10000 * 72);
    for i in 0..10000 {
        let _ = writeln!(
            text,
            "smb://h/share/file-{i:05}.txt\t{i}\t(regular)\ttime::modified={}",
            1790537811 + (i as i64 % 100)
        );
    }
    let l = build_listing(&text, false, d.path().to_str().unwrap()).unwrap();
    assert_eq!(
        std::mem::size_of::<crate::backend::listing::GioMeta>(),
        24,
        "one record per gio row is 24 bytes"
    );
    assert_eq!(l.gio_meta.len(), 10000);
    assert_eq!(
        l.gio_meta.capacity(),
        l.gio_meta.len(),
        "the store is shrunk to its length"
    );
    assert!(
        l.gio_meta.windows(2).all(|w| w[0].name_off < w[1].name_off),
        "build order keeps offsets increasing for the binary search"
    );
}

#[test]
fn only_a_gvfs_path_takes_the_gio_branch() {
    assert!(is_gvfs(Path::new(
        "/run/user/1000/gvfs/smb-share:server=192.168.21.25,share=isos/dir"
    )));
    assert!(!is_gvfs(Path::new("/home/gm")));
    assert!(!is_gvfs(Path::new("/run/user/1000/doc/x")));
}

#[test]
fn pre_1970_unsigned_mtime_and_missing_mtime_are_accepted() {
    let old = parse_line(
        &format!(
            "{}/old.txt\t0\t(regular)\ttime::modified=18446744073393932416 unix::mode=33152",
            NAS
        ),
        false,
    )
    .unwrap()
    .expect("pre-1970 row");
    assert_eq!(old.mtime, -315_619_200, "1960-01-01 wraps as signed Unix seconds");
    assert_eq!(old.unix_mode, Some(33152));

    let undated_three = parse_line("dav://h/share/nodate.txt\t10\t(regular)", false)
        .unwrap()
        .expect("three-field WebDAV row");
    assert_eq!((undated_three.name.as_str(), undated_three.size, undated_three.mtime), ("nodate.txt", 10, 0));
    assert_eq!(undated_three.unix_mode, None);

    let undated_four = parse_line("dav://h/share/nodate2.txt\t12\t(regular)\tunix::mode=33188", false)
        .unwrap()
        .expect("four-field row without time::modified");
    assert_eq!((undated_four.mtime, undated_four.unix_mode), (0, Some(33188)));

    let undated_link = parse_line(
        "dav://h/share/lnk\t5\t(symlink)\tstandard::symlink-target=a.txt unix::mode=41471",
        false,
    )
    .unwrap()
    .expect("symlink without time::modified");
    assert_eq!((undated_link.target.as_str(), undated_link.mtime, undated_link.unix_mode), ("a.txt", 0, Some(41471)));
}

#[test]
fn nfs_and_sftp_writable_asks_dir_writable_instead_of_owner_bit() {
    use std::os::unix::fs::PermissionsExt;
    struct Guard {
        dirs: Vec<std::path::PathBuf>,
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            for dir in &self.dirs {
                let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755));
            }
            crate::backend::gvfsroot::set_test_run_user(None);
        }
    }
    let d = TestDir::new("gvfs-writable-backends");
    let nfs_ro = d.dir("1000/gvfs/nfs:host=nas,prefix=/export/root-owned");
    let sftp_grp = d.dir("1000/gvfs/sftp:host=nas,user=gm/group-writable");
    std::fs::set_permissions(&sftp_grp, std::fs::Permissions::from_mode(0o575)).unwrap();
    let smb_rw = d.dir("1000/gvfs/smb-share:server=nas,share=lab/rw");
    let smb_ro = d.dir("1000/gvfs/smb-share:server=nas,share=lab/ro");
    std::fs::set_permissions(&smb_ro, std::fs::Permissions::from_mode(0o500)).unwrap();
    let _guard = Guard { dirs: vec![sftp_grp.clone(), smb_ro.clone()] };
    crate::backend::gvfsroot::set_test_run_user(Some(d.path()));
    let text = "nfs://nas/export/a.txt\t1\t(regular)\ttime::modified=1\n";

    // NFS root-owned 0755 (0o200 set, access(W_OK) false) must be read-only.
    let calls = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let seen = std::rc::Rc::clone(&calls);
    let listing = rows::with_test_dir_writable(
        move |_| {
            seen.set(seen.get() + 1);
            false
        },
        || build_listing(text, false, nfs_ro.to_str().unwrap()).unwrap(),
    );
    assert_eq!(listing.base_writable, Some(false), "NFS 0755 owned by root is read-only");
    assert_eq!(calls.get(), 1, "NFS asks dir_writable once");

    // SFTP group/ACL-writable 0575 (0o200 clear, access(W_OK) true) must stay writable.
    calls.set(0);
    let seen = std::rc::Rc::clone(&calls);
    let listing = rows::with_test_dir_writable(
        move |_| {
            seen.set(seen.get() + 1);
            true
        },
        || build_listing(text, false, sftp_grp.to_str().unwrap()).unwrap(),
    );
    assert_eq!(listing.base_writable, Some(true), "SFTP group-writable folder stays writable");
    assert_eq!(calls.get(), 1, "SFTP asks dir_writable once");

    // Real access(2) on a symlink to root-owned /usr (0755) when running non-root.
    if !crate::backend::ops::dir_writable(Path::new("/usr")) {
        let link = d.join("1000/gvfs/nfs:host=nas,prefix=/export/usr-link");
        std::os::unix::fs::symlink("/usr", &link).unwrap();
        let listing = build_listing(text, false, link.to_str().unwrap()).unwrap();
        assert_eq!(listing.base_writable, Some(false), "real access(2) marks root 0755 read-only");
    }

    // Synthetic-mode SMB keeps the S_IWUSR shortcut and skips dir_writable.
    calls.set(0);
    let seen = std::rc::Rc::clone(&calls);
    let (rw_l, ro_l) = rows::with_test_dir_writable(
        move |_| {
            seen.set(seen.get() + 1);
            false
        },
        || {
            (
                build_listing(text, false, smb_rw.to_str().unwrap()).unwrap(),
                build_listing(text, false, smb_ro.to_str().unwrap()).unwrap(),
            )
        },
    );
    assert_eq!(rw_l.base_writable, Some(true));
    assert_eq!(ro_l.base_writable, Some(false));
    assert_eq!(calls.get(), 0, "SMB uses synthetic S_IWUSR without calling dir_writable");
}

#[test]
fn a_shortcut_row_without_unix_mode_is_not_classified_as_a_regular_file() {
    let row = parse_line(
        "google-drive://u@gmail.com/MyDoc\t0\t(shortcut)\ttime::modified=1790537811",
        false,
    )
    .unwrap()
    .expect("shortcut row");
    assert!(!row.is_dir && !row.is_symlink);
    assert_eq!(row.unix_mode, None);
    let mode = mode_for(row.kind);
    assert_ne!(
        mode & 0o170000,
        0o100000,
        "a shortcut without unix::mode must never get regular-file mode"
    );
    assert_eq!(mode, 0o120777, "shortcut fallback matches GVFS FUSE S_IFLNK");

    let special = parse_line(
        "smb://h/s/dev\t0\t(special)\ttime::modified=1790537811",
        false,
    )
    .unwrap()
    .expect("special row");
    assert_eq!(mode_for(special.kind), 0);
}
