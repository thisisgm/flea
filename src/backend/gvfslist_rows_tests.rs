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
    assert_eq!(mode_for(row.is_dir, row.is_symlink), 0o100700);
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
    assert_eq!(mode_for(row.is_dir, row.is_symlink), 0o40700);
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
    assert_eq!(mode_for(row.is_dir, row.is_symlink), 0o120777);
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
        "smb://h/f\t10\t(regular)",
        "smb://h/f\tnotnum\t(regular)\ttime::modified=1",
        "smb://h/f\t1\t(bogus)\ttime::modified=1",
        "smb://h/f\t1\t(regular)\tno-mtime-here",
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
