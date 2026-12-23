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
        let args = arguments(op, "/source", "gdrive:target", false);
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
