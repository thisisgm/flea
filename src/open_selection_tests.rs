//! The real child opener must preflight a selection before starting any application.
use super::*;

fn batch_child(paths: &[PathBuf], path: OsString, data: &Path) -> std::process::Output {
    let mut args = vec!["flea".to_string(), "--open-selection".to_string()];
    args.extend(paths.iter().map(|path| path.to_string_lossy().into_owned()));
    run_child_with(
        "FLEA_TEST_DISPATCH",
        args.join("\n").as_ref(),
        path,
        &[
            ("XDG_DATA_HOME", data.as_os_str()),
            ("XDG_DATA_DIRS", data.as_os_str()),
        ],
    )
}

fn fixture_batch() -> (crate::backend::testdir::TestDir, OsString, PathBuf, PathBuf) {
    let dir = crate::backend::testdir::TestDir::new("open-selection");
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.join("launches");
    dir.executable("bin/gio", format!(r#"#!/bin/sh
case "$1" in
info) case "$3" in *.txt) type=text/plain;; *.unknown) type=application/x-flea-unknown;; *.blob) type=application/zip;; *) type=image/png;; esac; printf '  standard::content-type: %s\n' "$type";;
mime) case "$2" in application/x-flea-unknown) exit 0;; text/plain) app=text.desktop;; *) app=images.desktop;; esac; printf "Default application for '%s': %s\n\t%s\n" "$2" "$app" "$app";;
launch) printf '%s\n' "$*" >> '{}';;
*) exit 1;;
esac
"#, log.display()).as_bytes(), 0o755);
    let data = dir.join("share");
    std::fs::create_dir_all(data.join("applications")).unwrap();
    for app in ["text", "images"] {
        std::fs::write(
            data.join(format!("applications/{app}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={app}\nExec=/bin/true %F\n"),
        )
        .unwrap();
    }
    let mut path = bin.into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    (dir, path, data, log)
}

#[test]
fn pb_rest_2_selection_groups_files_by_default_application() {
    let (dir, path, data, log) = fixture_batch();
    let paths: Vec<_> = ["one.png", "note.txt", "two.png", "three.png"]
        .iter()
        .map(|name| dir.file(name, "ordinary data"))
        .collect();
    let out = batch_child(&paths, path, &data);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let calls = std::fs::read_to_string(log).unwrap();
    let calls: Vec<_> = calls
        .lines()
        .filter(|line| line.starts_with("launch "))
        .collect();
    assert_eq!(calls.len(), 2, "one launch per default application");
    assert!(calls[0].ends_with(&format!(
        "{} {} {}",
        paths[0].display(),
        paths[2].display(),
        paths[3].display()
    )));
    assert!(calls[1].ends_with(&paths[1].to_string_lossy().to_string()));
}

#[test]
fn pb_rest_2_selection_refuses_a_folder_before_any_application_starts() {
    let (dir, path, data, log) = fixture_batch();
    let file = dir.file("one.png", "ordinary data");
    let folder = dir.join("folder");
    std::fs::create_dir(&folder).unwrap();
    let out = batch_child(&[file, folder], path, &data);
    assert_eq!(out.status.code(), Some(crate::open::FAILED));
    assert!(String::from_utf8_lossy(&out.stdout).contains("feedback.refusal.folder_with_files"));
    assert!(!log.exists(), "preflight refuses the entire selection");
}

#[test]
fn pb_rest_2_selection_missing_default_refuses_before_any_application_starts() {
    let (dir, path, data, log) = fixture_batch();
    let image = dir.file("one.png", "ordinary data");
    let unknown = dir.file("last.unknown", "ordinary data");
    let out = batch_child(&[image, unknown], path, &data);
    assert_eq!(out.status.code(), Some(crate::open::FAILED));
    assert!(
        !log.exists(),
        "an earlier group must not launch before the missing default is found"
    );
}

#[test]
fn pb_rest_2_selection_program_refuses_before_any_application_starts() {
    let (dir, path, data, log) = fixture_batch();
    let image = dir.file("one.png", "ordinary data");
    dir.executable("last.sh", b"#!/bin/sh\nexit 0\n", 0o755);
    let out = batch_child(&[image, dir.join("last.sh")], path, &data);
    assert_eq!(out.status.code(), Some(crate::open::FAILED));
    assert!(String::from_utf8_lossy(&out.stdout).contains("feedback.refusal.programs"));
    assert!(!log.exists(), "a run decision refuses the entire batch");
}

#[test]
fn pb_rest_2_selection_archive_mime_refuses_before_any_application_starts() {
    let (dir, path, data, log) = fixture_batch();
    let image = dir.file("one.png", "ordinary data");
    let archive = dir.file("last.blob", "ordinary data");
    let out = batch_child(&[image, archive], path, &data);
    assert_eq!(out.status.code(), Some(crate::open::FAILED));
    assert!(String::from_utf8_lossy(&out.stdout).contains("feedback.refusal.archives"));
    assert!(!log.exists());
}

// GH350 (#350, #288): two default applications, each with its own Exec, and every gio launch logged as one line.
fn gh350_fixture(viewer: &str) -> (crate::backend::testdir::TestDir, OsString, PathBuf, PathBuf) {
    let dir = crate::backend::testdir::TestDir::new("gh350-selection");
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.join("launches");
    dir.executable("bin/gio", format!(r#"#!/bin/sh
case "$1" in
info) case "$3" in *.png) type=image/png;; *unclaimed*) type=application/x-unclaimed;; *) type=text/plain;; esac; printf '  standard::content-type: %s\n' "$type";;
mime) case "$2" in image/png) app=viewer.desktop;; text/plain) app=editor.desktop;; *) exit 0;; esac; printf "Default application for '%s': %s\n\t%s\n" "$2" "$app" "$app";;
launch) printf '%s\n' "$*" >> '{}';;
*) exit 1;;
esac
"#, log.display()).as_bytes(), 0o755);
    let data = dir.join("share");
    std::fs::create_dir_all(data.join("applications")).unwrap();
    for (app, exec) in [("viewer", viewer), ("editor", "/bin/true %F")] {
        std::fs::write(
            data.join(format!("applications/{app}.desktop")),
            format!("[Desktop Entry]\nType=Application\nName={app}\nExec={exec}\n"),
        )
        .unwrap();
    }
    let mut path = bin.into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    (dir, path, data, log)
}

fn gh350_marked(dir: &crate::backend::testdir::TestDir) -> Vec<PathBuf> {
    ["one.png", "notes.txt", "two.png", "three.png"]
        .iter()
        .map(|name| dir.file(name, "plain data"))
        .collect()
}

fn gh350_launches(log: &Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("launch "))
        .map(str::to_owned)
        .collect()
}

#[test]
fn gh350_mixed_selection_launches_each_default_once_in_selection_order() {
    let (dir, path, data, log) = gh350_fixture("/bin/true %F");
    let paths = gh350_marked(&dir);
    let out = batch_child(&paths, path, &data);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let calls = gh350_launches(&log);
    assert_eq!(calls.len(), 2, "three images and one text need two launches: {calls:?}");
    assert!(calls[0].contains("viewer.desktop "), "first selected handler first: {calls:?}");
    assert!(calls[0].ends_with(&format!("{} {} {}", paths[0].display(), paths[2].display(), paths[3].display())));
    assert!(calls[1].contains("editor.desktop ") && calls[1].ends_with(&paths[1].to_string_lossy().to_string()), "text goes only to its handler: {calls:?}");
}

// Finder's Open on several items: a default that takes one path is still handed every file, one launch per file in selection order.
#[test]
fn gh350_single_path_default_launches_once_per_file_in_selection_order() {
    for code in ["%f", "%u"] {
        let (dir, path, data, log) = gh350_fixture(&format!("/bin/true {code}"));
        let paths = gh350_marked(&dir);
        let out = batch_child(&paths, path, &data);
        assert_eq!(out.status.code(), Some(0), "{code}: {}", String::from_utf8_lossy(&out.stderr));
        let calls = gh350_launches(&log);
        assert_eq!(calls.len(), 4, "{code}: three single-path launches and one list launch: {calls:?}");
        for (call, index) in calls[..3].iter().zip([0, 2, 3]) {
            assert!(call.contains("viewer.desktop ") && call.ends_with(&paths[index].to_string_lossy().to_string()), "{code}: {calls:?}");
        }
        assert!(calls[3].contains("editor.desktop ") && calls[3].ends_with(&paths[1].to_string_lossy().to_string()), "{code}: {calls:?}");
    }
}

#[test]
fn gh350_invalid_last_target_refuses_the_whole_batch_before_any_launch() {
    for invalid in ["folder", "missing", "default", "program", "archive"] {
        let (dir, path, data, log) = gh350_fixture("/bin/true %F");
        let mut paths = gh350_marked(&dir);
        paths.push(match invalid {
            "folder" => {
                let folder = dir.join("folder");
                std::fs::create_dir(&folder).unwrap();
                folder
            }
            "missing" => dir.join("missing.txt"),
            "default" => dir.file("unclaimed.txt", "data"),
            "program" => dir.executable("program.sh", b"#!/bin/sh\nexit 0\n", 0o755),
            "archive" => dir.file("backup.zip", "data"),
            _ => unreachable!(),
        });
        let out = batch_child(&paths, path, &data);
        assert_eq!(out.status.code(), Some(crate::open::FAILED), "{invalid} must refuse the batch");
        assert!(gh350_launches(&log).is_empty(), "{invalid} must refuse before any launch");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let expected = match invalid {
            "folder" => Some("feedback.refusal.folder_with_files"),
            "missing" => Some("feedback.refusal.not_loaded"),
            "program" => Some("feedback.refusal.programs"),
            "archive" => Some("feedback.refusal.archives"),
            _ => None,
        };
        assert_eq!(crate::json::field_str(&stdout, "refusal").as_deref(), expected, "{invalid} must use its own refusal branch");
        assert!(!stdout.contains("\"ask\""), "a batch never opens a single-file card");
    }
}

#[test]
fn default_open_selection_uses_xdg_open_when_gio_is_missing() {
    let dir = crate::backend::testdir::TestDir::new("xdg-open-selection");
    let path = dir.dir("bin");
    let log = dir.join("xdg-open.log");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$1" >> '{}'
"#,
        log.display(),
    );
    dir.executable("bin/xdg-open", script.as_bytes(), 0o755);
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, path.join("timeout")).expect("timeout is linked");
    let paths = [dir.file("first.txt", "text"), dir.file("second.txt", "text")];
    let data = dir.dir("data");
    let open = |files| batch_child(files, path.clone().into_os_string(), &data);

    let invalid = [paths[0].clone(), dir.join("missing.txt")];
    assert_eq!(open(&invalid).status.code(), Some(crate::open::FAILED));
    assert!(!log.exists());

    let archive = [paths[0].clone(), dir.file("archive.zip", "data")];
    assert_eq!(open(&archive).status.code(), Some(crate::open::FAILED));
    assert!(!log.exists());

    assert!(open(&paths).status.success());
    let launched = std::fs::read_to_string(log).unwrap();
    assert_eq!(
        launched.lines().map(Path::new).collect::<Vec<_>>(),
        paths.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
    );
}

#[test]
fn extensionless_archives_refuse_the_batch_without_gio() {
    let dir = crate::backend::testdir::TestDir::new("xdg-open-extensionless-archive");
    let path = dir.dir("bin");
    let log = dir.join("xdg-open.log");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display());
    dir.executable("bin/xdg-open", script.as_bytes(), 0o755);
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, path.join("timeout")).expect("timeout is linked");
    let data = dir.dir("data");
    let file = dir.file("first.txt", "text");
    let bundle = dir.join("bundle");
    let mut tar = [0; 512];
    tar[257..263].copy_from_slice(b"ustar\0");

    for header in [
        &b"PK\x03\x04"[..],
        b"PK\x05\x06",
        b"\x1f\x8b\x08",
        b"\xfd7zXZ\0",
        b"\x28\xb5\x2f\xfd",
        b"BZh91AY&SY",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!\x1a\x07\x00",
        b"Rar!\x1a\x07\x01\x00",
        &tar,
    ] {
        std::fs::write(&bundle, header).unwrap();
        let out = batch_child(
            &[file.clone(), bundle.clone()],
            path.clone().into_os_string(),
            &data,
        );
        assert_eq!(out.status.code(), Some(crate::open::FAILED), "{header:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            crate::json::field_str(&stdout, "refusal").as_deref(),
            Some("feedback.refusal.archives"),
            "{header:?}",
        );
        assert!(!log.exists(), "archive preflight must precede every launch");
    }
}

#[test]
fn extension_typed_zip_documents_and_svgz_open_without_gio() {
    let dir = crate::backend::testdir::TestDir::new("xdg-open-typed-documents");
    let path = dir.dir("bin");
    let log = dir.join("xdg-open.log");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\n", log.display());
    dir.script("bin/xdg-open", &script);
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, path.join("timeout")).expect("timeout is linked");
    let data = dir.dir("data");
    dir.dir("data/mime");
    dir.file(
        "data/mime/globs2",
        concat!(
            "100:application/epub+zip:*.epub\n",
            "100:application/vnd.oasis.opendocument.text:*.odt\n",
            "100:image/svg+xml-compressed:*.svgz\n",
        ),
    );
    let paths = [
        ("book.epub", &b"PK\x03\x04"[..]),
        ("letter.odt", b"PK\x03\x04"),
        ("image.svgz", b"\x1f\x8b\x08"),
    ]
    .map(|(name, header)| {
        let file = dir.join(name);
        std::fs::write(&file, header).unwrap();
        file
    });

    let out = batch_child(&paths, path.into_os_string(), &data);
    assert!(
        out.status.success(),
        "stdout: {:?}, stderr: {:?}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let launched = std::fs::read_to_string(log).unwrap();
    assert_eq!(
        launched.lines().map(Path::new).collect::<Vec<_>>(),
        paths.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
    );
}
