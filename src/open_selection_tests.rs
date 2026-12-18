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

#[test]
fn open_selection_with_empty_mime_child() {
    if let Ok(value) = std::env::var("FLEA_TEST_EMPTY_MIME_SELECTION") {
        let paths: Vec<_> = value.lines().map(String::from).collect();
        std::process::exit(super::super::selection::open_selected_with_mime(&paths, || {
            crate::backend::mime::Db::from_str("")
        }));
    }
}

fn batch_child_with_empty_mime(paths: &[PathBuf], path: &Path) -> std::process::Output {
    let args: Vec<_> = paths.iter().map(|path| path.to_str().unwrap()).collect();
    std::process::Command::new("timeout")
        .arg("30")
        .arg(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "open::tests::selection_tests::open_selection_with_empty_mime_child",
            "--nocapture",
        ])
        .env("FLEA_TEST_EMPTY_MIME_SELECTION", args.join("\n"))
        .env("PATH", path)
        .output()
        .expect("the opener runs")
}

fn fixture_batch() -> (crate::backend::testdir::TestDir, OsString, PathBuf, PathBuf) {
    let dir = crate::backend::testdir::TestDir::new("open-selection");
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.join("launches");
    dir.executable("bin/gio", format!(r#"#!/bin/sh
case "$1" in
info) case "$3" in *.txt) type=text/plain;; *.unknown) type=application/x-flea-unknown;;
      *.blob) type=application/zip;; *) type=image/png;; esac
      printf '  standard::content-type: %s\n' "$type";;
mime) case "$2" in application/x-flea-unknown) exit 0;; text/plain) app=text.desktop;;
      *) app=images.desktop;; esac
      printf "Default application for '%s': %s\n\t%s\n" "$2" "$app" "$app";;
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

// GH350 (#350, #288): each default has its own Exec. Log one line per gio launch.
fn gh350_fixture(viewer: &str) -> (crate::backend::testdir::TestDir, OsString, PathBuf, PathBuf) {
    let dir = crate::backend::testdir::TestDir::new("gh350-selection");
    let bin = dir.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let log = dir.join("launches");
    dir.executable("bin/gio", format!(r#"#!/bin/sh
case "$1" in
info) case "$3" in *.png) type=image/png;; *unclaimed*) type=application/x-unclaimed;;
      *) type=text/plain;; esac
      printf '  standard::content-type: %s\n' "$type";;
mime) case "$2" in image/png) app=viewer.desktop;; text/plain) app=editor.desktop;; *) exit 0;; esac
      printf "Default application for '%s': %s\n\t%s\n" "$2" "$app" "$app";;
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
    let expected = format!("{} {} {}", paths[0].display(), paths[2].display(), paths[3].display());
    assert!(calls[0].ends_with(&expected));
    assert!(calls[1].contains("editor.desktop "), "text handler: {calls:?}");
    assert!(calls[1].ends_with(&paths[1].to_string_lossy().to_string()));
}

// Match Finder's Open on several items with one launch per file in selection order.
#[test]
fn gh350_single_path_default_launches_once_per_file_in_selection_order() {
    for code in ["%f", "%u"] {
        let (dir, path, data, log) = gh350_fixture(&format!("/bin/true {code}"));
        let paths = gh350_marked(&dir);
        let out = batch_child(&paths, path, &data);
        assert_eq!(out.status.code(), Some(0), "{code}: {}", String::from_utf8_lossy(&out.stderr));
        let calls = gh350_launches(&log);
        assert_eq!(calls.len(), 4, "{code}: expected four launches: {calls:?}");
        for (call, index) in calls[..3].iter().zip([0, 2, 3]) {
            assert!(call.contains("viewer.desktop "), "{code}: {calls:?}");
            assert!(
                call.ends_with(&paths[index].to_string_lossy().to_string()),
                "{code}: {calls:?}",
            );
        }
        assert!(calls[3].contains("editor.desktop "), "{code}: {calls:?}");
        assert!(calls[3].ends_with(&paths[1].to_string_lossy().to_string()), "{code}: {calls:?}");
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
        let refusal = crate::json::field_str(&stdout, "refusal");
        assert_eq!(refusal.as_deref(), expected, "{invalid} must use its own refusal branch");
        assert!(!stdout.contains("\"ask\""), "a batch never opens a single-file card");
    }
}

fn xdg_open_fixture(name: &str) -> (crate::backend::testdir::TestDir, PathBuf, PathBuf) {
    let dir = crate::backend::testdir::TestDir::new(name);
    let path = dir.dir("bin");
    let log = dir.join("xdg-open.log");
    let script = format!(
        r#"#!/bin/sh
printf '%s\n' "$1" >> '{}'
"#,
        log.display(),
    );
    dir.script("bin/xdg-open", &script);
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, path.join("timeout")).expect("timeout is linked");
    (dir, path, log)
}

#[test]
fn default_open_selection_uses_xdg_open_when_gio_is_missing() {
    let (dir, path, log) = xdg_open_fixture("xdg-open-selection");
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
fn extensionless_and_unknown_extension_archives_refuse_the_batch_without_gio() {
    let (dir, path, log) = xdg_open_fixture("xdg-open-archive-headers");
    let file = dir.file("first.txt", "text");
    let mut tar = [0; 512];
    tar[257..263].copy_from_slice(b"ustar\0");

    let headers = [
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
    ];
    let archives = headers
        .into_iter()
        .map(|header| ("bundle", header))
        .chain([("mystery.dat", &b"PK\x03\x04"[..])]);
    for (name, header) in archives {
        let bundle = dir.join(name);
        std::fs::write(&bundle, header).unwrap();
        let out = batch_child_with_empty_mime(&[file.clone(), bundle], &path);
        assert_eq!(out.status.code(), Some(crate::open::FAILED), "{name}: {header:?}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(
            crate::json::field_str(&stdout, "refusal").as_deref(),
            Some("feedback.refusal.archives"),
            "{name}: {header:?}",
        );
        assert!(!log.exists(), "archive preflight must precede every launch");
    }
}

#[test]
fn document_containers_open_without_gio_with_or_without_mime_globs() {
    let (dir, path, log) = xdg_open_fixture("xdg-open-document-containers");
    let data = dir.dir("data");
    dir.dir("data/mime");
    dir.file(
        "data/mime/globs2",
        concat!(
            "100:application/vnd.openxmlformats-officedocument.wordprocessingml.document:*.docx\n",
            "100:application/epub+zip:*.epub\n",
            "100:application/vnd.oasis.opendocument.text:*.odt\n",
            "100:image/svg+xml-compressed:*.svgz\n",
        ),
    );
    let paths = [
        ("book.epub", &b"PK\x03\x04"[..]),
        ("letter.odt", b"PK\x03\x04"),
        ("image.svgz", b"\x1f\x8b\x08"),
        ("letter.docx", b"PK\x03\x04"),
        ("BOOK.EPUB", b"PK\x03\x04"),
        ("LETTER.ODT", b"PK\x03\x04"),
        ("IMAGE.SVGZ", b"\x1f\x8b\x08"),
        ("LETTER.DOCX", b"PK\x03\x04"),
    ]
    .map(|(name, header)| {
        let file = dir.join(name);
        std::fs::write(&file, header).unwrap();
        file
    });

    for with_globs in [false, true] {
        std::fs::write(&log, "").unwrap();
        let out = if with_globs {
            batch_child(&paths, path.clone().into_os_string(), &data)
        } else {
            batch_child_with_empty_mime(&paths, &path)
        };
        assert!(
            out.status.success(),
            "with_globs={with_globs}, stdout: {:?}, stderr: {:?}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        let launched = std::fs::read_to_string(&log).unwrap();
        assert_eq!(
            launched.lines().map(Path::new).collect::<Vec<_>>(),
            paths.iter().map(PathBuf::as_path).collect::<Vec<_>>(),
        );
    }
}
