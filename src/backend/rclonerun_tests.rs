use super::*;

#[test]
fn rclone_child_targets_distinguish_the_remote_root_from_a_colon_folder() {
    for (folder, expected) in [
        ("gdrive:", "gdrive:item"),
        ("gdrive:photos", "gdrive:photos/item"),
        ("gdrive:photos/", "gdrive:photos/item"),
        ("gdrive:photos:", "gdrive:photos:/item"),
        ("gdrive::", "gdrive::/item"),
        ("gdrive:/absolute/remote:", "gdrive:/absolute/remote:/item"),
    ] {
        assert_eq!(child_target(folder, "item"), expected);
    }
}

#[test]
fn rclone_commands_force_source_traversal_and_skip_reporting_despite_backend_overrides() {
    for op in ["copy", "copyto", "check"] {
        let args = arguments(op, "/source", "gdrive:target", false, &[]);
        for flag in [
            "--copy-links=false",
            "--links=false",
            "--local-links=false",
            "--skip-links=false",
            "--skip-specials=false",
            "--one-file-system=false",
        ] {
            assert!(args.iter().any(|arg| arg == flag), "{op} {flag}");
        }
    }
}

#[test]
fn rclone_skip_notices_fail_even_when_the_child_exits_successfully() {
    for msg in [
        "Can't follow symlink without -L/--copy-links",
        "Can't transfer non file/directory",
    ] {
        let mut log = Log::default();
        log.line(&format!(
            r#"{{"level":"notice","object":"deep/skipped","msg":"{}"}}"#,
            msg
        ));
        log.line(r#"{"level":"info","msg":"1 matching files"}"#);
        for checking in [false, true] {
            assert!(verdict(true, &log, "tree", "gdrive", checking)
                .unwrap_err()
                .contains("deep/skipped"));
        }
    }
}

#[test]
fn l8_two_names_the_remote_would_spell_alike_are_refused_before_anything_is_sent() {
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::backend::testdir::TestDir::new("rclonelossy");
    let paths: Vec<String> = [b"clip-\xff.txt", b"clip-\xfe.txt"]
        .iter()
        .map(|name| {
            let path = dir.path().join(std::ffi::OsStr::from_bytes(*name));
            std::fs::write(&path, "x").unwrap();
            path.exact_text().into_owned()
        })
        .collect();
    let items: Vec<_> = paths.iter().map(|path| Selected::inspect(path).unwrap()).collect();
    let send = Send {
        remote: "nas".into(),
        folder: String::new(),
        paths,
        request: 1,
        selection: None,
    };
    let refused = prepare(&send, &items, &AtomicBool::new(false)).err().unwrap();
    assert_eq!(refused, "Selected items have the same destination name.");
}

#[test]
fn rclone_batch_accepts_special_printable_names_and_falls_back_on_controls_or_raw_bytes() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    for safe in [
        "plain.txt",
        "-leading-dash.txt",
        " two words ",
        "#comment;semi+plus.txt",
        "glob*[?]{a,b}\\slash.txt",
        "caf\u{e9}.txt",
    ] {
        assert_eq!(batch::list_safe_name(OsStr::new(safe)), Some(safe));
    }
    for unsafe_bytes in [
        b"line\nbreak.txt".as_slice(),
        b"cr\rname.txt".as_slice(),
        b"\ttab.txt".as_slice(),
        b"del\x7f.txt".as_slice(),
        b"ctrl\x01.txt".as_slice(),
        b"raw-\xff.txt".as_slice(),
        b".".as_slice(),
        b"..".as_slice(),
        b"".as_slice(),
    ] {
        assert_eq!(
            batch::list_safe_name(OsStr::from_bytes(unsafe_bytes)),
            None,
            "{unsafe_bytes:?}"
        );
    }
}

#[test]
fn rclone_batch_plan_groups_regular_files_per_folder_and_keeps_folders_singles_and_unsafe_separate() {
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::backend::testdir::TestDir::new("rcloneplan");
    dir.dir("a");
    dir.dir("b");
    dir.dir("c");
    let a1 = dir.file("a/one.txt", "1");
    let a2 = dir.file("a/-two.txt", "2");
    let a_dir = dir.dir("a/sub");
    let a_nl = dir.path().join("a").join(std::ffi::OsStr::from_bytes(b"nl\nfile.txt"));
    std::fs::write(&a_nl, "3").unwrap();
    let b1 = dir.file("b/solo.txt", "4");
    let c1 = dir.file("c/x.txt", "5");
    let c2 = dir.file("c/y.txt", "6");
    let paths: Vec<String> = [&a1, &a_dir, &a2, &a_nl, &b1, &c1, &c2]
        .iter()
        .map(|p| p.exact_text().into_owned())
        .collect();
    let items: Vec<_> = paths.iter().map(|p| Selected::inspect(p).unwrap()).collect();
    let units = batch::plan(&paths, &items);
    assert_eq!(units.len(), 5);
    assert!(matches!(&units[0], batch::Unit::Batch { items, .. } if items.len() == 2));
    assert!(matches!(&units[1], batch::Unit::Single { path, .. } if path.ends_with("/sub")));
    assert!(matches!(&units[2], batch::Unit::Single { path, .. } if path.contains('\n')));
    assert!(matches!(&units[3], batch::Unit::Single { path, .. } if path.ends_with("/solo.txt")));
    assert!(matches!(&units[4], batch::Unit::Batch { items, .. } if items.len() == 2));
}

#[test]
fn rclone_batch_arguments_pass_files_from_raw_and_keep_safety_flags() {
    let copy_args = batch::batch_arguments("copy", "/src", "gdrive:dest", false, true, &[]);
    assert!(copy_args.iter().any(|a| a == "--ignore-times"));
    assert!(!copy_args.iter().any(|a| a == "--create-empty-src-dirs"));
    let pos = copy_args.iter().position(|a| a == "--files-from-raw").unwrap();
    assert_eq!(copy_args[pos + 1], "-");
    assert_eq!(copy_args[pos + 2], "--");
    assert_eq!(copy_args[pos + 3], "/src");
    assert_eq!(copy_args[pos + 4], "gdrive:dest");

    let check_args = batch::batch_arguments("check", "/src", "gdrive:dest", true, false, &[]);
    assert!(check_args.iter().any(|a| a == "--one-way"));
    assert!(check_args.iter().any(|a| a == "--size-only=true"));
    let pos = check_args.iter().position(|a| a == "--files-from-raw").unwrap();
    assert_eq!(check_args[pos + 1], "-");
}

#[test]
fn rclone_batch_resolution_attributes_per_file_failures_and_catches_vanished_check_files() {
    let dir = crate::backend::testdir::TestDir::new("rcloneresolve");
    let p1 = dir.file("good.txt", "ok");
    let p2 = dir.file("bad.txt", "no");
    let make = || {
        [&p1, &p2]
            .iter()
            .map(|p| {
                let text = p.to_string_lossy().into_owned();
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                batch::BatchItem {
                    path: text.clone(),
                    name,
                    selected: super::super::jobwork::capture(std::slice::from_ref(&text)),
                    size: 2,
                }
            })
            .collect::<Vec<_>>()
    };

    let mut log = Log::per_file();
    log.line(r#"{"level":"info","object":"good.txt","msg":"Copied (new)"}"#);
    log.line(r#"{"level":"error","object":"bad.txt","msg":"Failed to copy: permission denied"}"#);
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    let copied = batch::resolve_copy(false, &log, make(), "gdrive", &mut failed, &mut errors);
    assert_eq!(copied.len(), 1);
    assert_eq!(copied[0].name, "good.txt");
    assert_eq!(failed.len(), 1);
    assert!(failed[0].0.ends_with("bad.txt"));
    assert_eq!(
        errors,
        ["Could not send bad.txt to gdrive. bad.txt: Failed to copy: permission denied"]
    );

    let mut check_log = Log::per_file();
    check_log.line(r#"{"level":"notice","msg":"1 matching files"}"#);
    let mut cfailed = Vec::new();
    let mut cerrors = Vec::new();
    batch::resolve_check(true, &check_log, make(), "gdrive", &mut cfailed, &mut cerrors);
    assert_eq!(cfailed.len(), 2);
    assert_eq!(cerrors, ["good.txt did not match on gdrive."]);
}
