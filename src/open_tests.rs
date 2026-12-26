use std::ffi::OsString;
use std::path::{Path, PathBuf};

// The child half: runs the opener only in the copy of this binary a test below starts, which alone carries the path.
#[test]
fn open_child() {
    if let Some(path) = std::env::var_os("FLEA_TEST_OPEN_ASK") {
        std::process::exit(super::open_ask(&path.to_string_lossy()));
    }
    if let Some(path) = std::env::var_os("FLEA_TEST_OPEN") {
        std::process::exit(super::open(&path.to_string_lossy()).unwrap_or_else(super::Refusal::report));
    }
    if let Some(line) = std::env::var_os("FLEA_TEST_DISPATCH") {
        let args: Vec<String> = line.to_string_lossy().split('\n').map(String::from).collect();
        std::process::exit(crate::runfile::dispatch(&args).unwrap_or(99));
    }
    if let Some(line) = std::env::var_os("FLEA_TEST_OPEN_WITH") {
        let parts: Vec<String> = line.to_string_lossy().split('\n').map(String::from).collect();
        let desktop = Path::new(&parts[0]);
        let target = Path::new(&parts[1]);
        let registry = crate::backend::menu_registry::Registry::default();
        let cancel = crate::backend::trashmanifest::Cancellation::default();
        let mut scope = flea::app_scope::Batch::default();
        let code = match registry.launch(desktop, &[target], &cancel, &mut scope) {
            Ok(()) => 0,
            Err(err) => {
                eprintln!("{err}");
                1
            }
        };
        std::process::exit(code);
    }
}

// A stub gio that logs every call, names FLEA_STUB_TYPE for any file and a default only for FLEA_STUB_CLAIMED, on a PATH only the child sees.
fn stub_gio(dir: &crate::backend::testdir::TestDir) -> (OsString, PathBuf) {
    let bin = dir.path().join("bin");
    std::fs::create_dir(&bin).expect("the stub dir is made");
    let log = dir.path().join("gio.log");
    let stub = format!(
        "#!/bin/sh\necho \"gio $*\" >> \"{}\"\nif [ \"$1\" = open ]; then exit ${{FLEA_STUB_OPEN:-1}}; fi\nif [ \"$1\" = launch ]; then exit 0; fi\nif [ \"$1\" = info ]; then echo \"  standard::content-type: ${{FLEA_STUB_TYPE:-application/octet-stream}}\"; exit 0; fi\nif [ \"$1\" = mime ] && [ \"$2\" = \"$FLEA_STUB_CLAIMED\" ]; then echo \"Default application for '$2': $FLEA_STUB_HANDLER\"; exit 0; fi\nif [ \"$1\" = mime ]; then echo \"No default applications for '$2'\"; exit 0; fi\nexit 1\n",
        log.display()
    );
    dir.executable("bin/gio", stub.as_bytes(), 0o755);
    let mut path = bin.into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    (path, log)
}

// The test binary again, running only the child half; libtest would refuse a bare --open.
fn run_child(var: &str, target: &Path, path: OsString) -> std::process::Output {
    run_child_with(var, target.as_os_str(), path, &[])
}

fn run_child_with(var: &str, value: &std::ffi::OsStr, path: OsString, env: &[(&str, &std::ffi::OsStr)]) -> std::process::Output {
    let mut command = std::process::Command::new("timeout");
    command
        .arg("30")
        .arg(std::env::current_exe().expect("the test binary"))
        .args(["--exact", "open::tests::open_child", "--nocapture", "--test-threads=1"])
        .env(var, value)
        .env("PATH", path);
    for key in [
        "FLEA_VK_PIN",
        "VK_DRIVER_FILES",
        "VK_ICD_FILENAMES",
        "FLEA_VK_DISABLE",
        "VK_LOADER_DRIVERS_DISABLE",
        "NODEVICE_SELECT",
        "FLEA_NODEVICE_SELECT",
    ] {
        command.env_remove(key);
    }
    command
        .envs(env.iter().copied())
        .output()
        .expect("the opener runs")
}

// A FIFO takes the OpenNormally route with no snapshot: open_ask answers 5 through a stub gio, and would block forever with no writer if it opened one.
#[test]
fn a_fifo_opens_normally_without_a_snapshot() {
    let dir = crate::backend::testdir::TestDir::new("open-fifo");
    let fifo = dir.path().join("pipe");
    assert!(std::process::Command::new("mkfifo").arg(&fifo).status().expect("mkfifo starts").success());
    let (path, log) = stub_gio(&dir);
    let out = run_child("FLEA_TEST_OPEN_ASK", &fifo, path);
    assert_eq!(out.status.code(), Some(crate::runfile::ASK_OPEN_WITH), "a fifo takes the OpenNormally route");
    assert!(String::from_utf8_lossy(&out.stdout).contains(r#"{"ask":"openWith"}"#), "the ask names Open with");
    let calls = std::fs::read_to_string(&log).expect("the stub logged");
    assert!(calls.contains(&format!("open {}", fifo.display())), "gio was asked to open the fifo");
}

// An in-process caller never hands a binary missing its run bit to gio, where an AppImage launcher would run it.
#[test]
fn an_in_process_open_refuses_a_binary_missing_its_bit_without_asking_gio() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::backend::testdir::TestDir::new("open-unbit-elf");
    let elf = dir.path().join("tool");
    let mut body = b"\x7fELF\x02\x01\x01".to_vec();
    body.resize(64, 0);
    std::fs::write(&elf, &body).expect("the binary is written");
    std::fs::set_permissions(&elf, std::fs::Permissions::from_mode(0o644)).expect("its run bit is off");
    let (path, log) = stub_gio(&dir);
    let out = run_child("FLEA_TEST_OPEN", &elf, path);
    assert_eq!(out.status.code(), Some(crate::runfile::NOT_EXECUTABLE), "the binary is refused under its own status");
    assert!(String::from_utf8_lossy(&out.stderr).contains("that file is a program"), "with the program sentence: {}", String::from_utf8_lossy(&out.stderr));
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(!calls.contains("gio open"), "gio was never asked to open it: {calls}");
}

fn fixture(dir: &crate::backend::testdir::TestDir, name: &str, bytes: &[u8], mode: u32) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).expect("the fixture is written");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("its mode is set");
    path
}

// An ELF carrying the AppImage tag, which the card names by its bytes.
fn appimage_bytes() -> Vec<u8> {
    let mut body = b"\x7fELF\x02\x01\x01\x00AI\x02".to_vec();
    body.resize(64, 0);
    body
}

// One desktop entry in a data root only the child reads; name None writes an entry with no Name= line.
fn handler_root(dir: &crate::backend::testdir::TestDir, name: Option<&str>) -> PathBuf {
    let apps = dir.path().join("share/applications");
    std::fs::create_dir_all(&apps).expect("the data root is made");
    let label = name.map(|n| format!("Name={}\n", n)).unwrap_or_default();
    std::fs::write(apps.join("flea-stub.desktop"), format!("[Desktop Entry]\nType=Application\n{}Exec=/bin/true %f\n", label)).expect("the entry is written");
    dir.path().join("share")
}

// R5: a 0644 script opens with its handler the way v0.3.8 did, asks no card and spawns nothing of its own.
#[test]
fn a_plain_script_opens_with_its_handler_and_asks_no_card() {
    let dir = crate::backend::testdir::TestDir::new("open-plain-script");
    let script = fixture(&dir, "plain.sh", b"#!/bin/sh\ntouch ran\n", 0o644);
    let (path, log) = stub_gio(&dir);
    let out = run_child_with("FLEA_TEST_OPEN_ASK", script.as_os_str(), path, &[("FLEA_STUB_OPEN", "0".as_ref())]);
    assert_eq!(out.status.code(), Some(0), "the handler took it: {}", String::from_utf8_lossy(&out.stderr));
    assert!(!String::from_utf8_lossy(&out.stdout).contains(r#""ask""#), "no card was asked for");
    let calls = std::fs::read_to_string(&log).expect("the stub logged");
    assert!(calls.contains(&format!("open {}", script.display())), "gio open was handed the script: {calls}");
    assert!(!dir.path().join("ran").exists() && !calls.contains("launch"), "nothing of Flea's own ran");
}

// F8: whether a file is claimed comes from the type gio info names, the one the Open with dialog reads, never from its name.
#[test]
fn the_open_with_ask_reads_the_type_gio_info_names() {
    let dir = crate::backend::testdir::TestDir::new("open-gio-type");
    let unnamed = fixture(&dir, "blob.zzzflea", b"\x00\x01\x02 binary", 0o644);
    let (path, _) = stub_gio(&dir);
    let claimed: &[(&str, &std::ffi::OsStr)] = &[("FLEA_STUB_TYPE", "text/plain".as_ref()), ("FLEA_STUB_CLAIMED", "text/plain".as_ref()), ("FLEA_STUB_HANDLER", "editor.desktop".as_ref())];
    let out = run_child_with("FLEA_TEST_OPEN_ASK", unnamed.as_os_str(), path.clone(), claimed);
    assert_eq!(out.status.code(), Some(super::FAILED), "a type gio says is claimed keeps the refusal, whatever the name says");
    let named = fixture(&dir, "blob.txt", b"\x00\x01\x02 binary", 0o644);
    let bare: &[(&str, &std::ffi::OsStr)] = &[("FLEA_STUB_TYPE", "application/octet-stream".as_ref()), ("FLEA_STUB_CLAIMED", "text/plain".as_ref()), ("FLEA_STUB_HANDLER", "editor.desktop".as_ref())];
    let out = run_child_with("FLEA_TEST_OPEN_ASK", named.as_os_str(), path, bare);
    assert_eq!(out.status.code(), Some(crate::runfile::ASK_OPEN_WITH), "a type gio says nobody claims asks Open with, whatever the name says");
}

// F3: the AppImage ask carries the desktop handler's id and its own Name, and no Name means no handler at all.
#[test]
fn an_appimage_ask_names_its_handler_by_its_own_name() {
    for (name, expect) in [(Some("Stub Manager"), r#""handlerId":"flea-stub.desktop","handlerName":"Stub Manager""#), (None, r#""handlerId":"","handlerName":"""#)] {
        let dir = crate::backend::testdir::TestDir::new("open-appimage-handler");
        let app = fixture(&dir, "app.AppImage", &appimage_bytes(), 0o755);
        let share = handler_root(&dir, name);
        let (path, log) = stub_gio(&dir);
        let env: &[(&str, &std::ffi::OsStr)] = &[("XDG_DATA_HOME", share.as_os_str()), ("FLEA_STUB_TYPE", "application/vnd.appimage".as_ref()),
                                               ("FLEA_STUB_CLAIMED", "application/vnd.appimage".as_ref()), ("FLEA_STUB_HANDLER", "flea-stub.desktop".as_ref())];
        let out = run_child_with("FLEA_TEST_OPEN_ASK", app.as_os_str(), path, env);
        assert_eq!(out.status.code(), Some(crate::runfile::ASK_RUN), "an executable AppImage asks the card");
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains(expect), "the ask names {expect}: {stdout}");
        assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("launch"), "asking launched nothing");
    }
}

// R5: on the window's own path too, a binary missing its bit is refused with no card and never reaches gio.
#[test]
fn a_window_open_refuses_a_binary_missing_its_bit_without_a_card() {
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(64, 0);
    for (name, bytes) in [("tool", elf), ("app.AppImage", appimage_bytes())] {
        let dir = crate::backend::testdir::TestDir::new("open-ask-unbit");
        let target = fixture(&dir, name, &bytes, 0o644);
        let (path, log) = stub_gio(&dir);
        let out = run_child_with("FLEA_TEST_OPEN_ASK", target.as_os_str(), path, &[("FLEA_STUB_OPEN", "0".as_ref())]);
        assert_eq!(out.status.code(), Some(crate::runfile::NOT_EXECUTABLE), "{} is refused under its own status", target.display());
        assert!(!String::from_utf8_lossy(&out.stdout).contains(r#""ask""#), "no card was asked for");
        assert!(String::from_utf8_lossy(&out.stderr).contains("that file is a program"), "with the program sentence");
        assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("gio open"), "gio was never asked to open it");
    }
}

// The mount table a box without a noexec volume reads: every path below it allows running.
const MOUNTS: &str = "1 0 8:1 / / rw - ext4 /dev/a rw\n";

// A binary missing its bit answers its own status and never the generic failure the window words as a missing application.
#[test]
fn a_binary_missing_its_bit_answers_its_own_status() {
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(64, 0);
    for (name, bytes) in [("tool", elf), ("app.AppImage", appimage_bytes())] {
        let dir = crate::backend::testdir::TestDir::new("open-unbit-status");
        let target = fixture(&dir, name, &bytes, 0o644);
        let opened = crate::runid::snapshot(&target).expect("the fixture is readable");
        assert_eq!(super::open_snapshot(&target, &opened, true, MOUNTS, &[]).unwrap_err().code, crate::runfile::NOT_EXECUTABLE, "{} answers its own status", name);
    }
}

// A program on a noexec volume answers the run card's status, and the same program on a volume that allows running still asks.
#[test]
fn a_program_on_a_noexec_volume_answers_the_run_card_status() {
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(64, 0);
    let dir = crate::backend::testdir::TestDir::new("open-noexec-status");
    let target = fixture(&dir, "tool", &elf, 0o755);
    let opened = crate::runid::snapshot(&target).expect("the fixture is readable");
    let noexec = format!("1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:99 / {} rw,noexec - tmpfs tmpfs rw\n", dir.path().display());
    assert_eq!(super::open_snapshot(&target, &opened, true, &noexec, &[]).unwrap_err().code, crate::runfile::RUN_NOEXEC, "the noexec volume refuses under the card's status");
    assert_eq!(super::open_snapshot(&target, &opened, true, MOUNTS, &[]).unwrap(), crate::runfile::ASK_RUN, "the same program on an exec volume asks");
}

// open() never asks the card, and a binary missing its bit still answers its own status with no handler run: open_normally answers only 0, 2 and 5.
#[test]
fn a_binary_missing_its_bit_answers_its_own_status_for_in_process_callers() {
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(64, 0);
    let dir = crate::backend::testdir::TestDir::new("open-unbit-ask-false");
    let target = fixture(&dir, "tool", &elf, 0o644);
    let opened = crate::runid::snapshot(&target).expect("the fixture is readable");
    assert_eq!(super::open_snapshot(&target, &opened, false, MOUNTS, &[]).unwrap_err().code, crate::runfile::NOT_EXECUTABLE, "the in-process caller gets the binary's own status");
}

// open() never asks the card, and a program on a noexec volume still answers the run card's status with no handler run: status 7 is never an open_normally answer.
#[test]
fn a_program_on_a_noexec_volume_answers_its_status_for_in_process_callers() {
    let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
    elf.resize(64, 0);
    let dir = crate::backend::testdir::TestDir::new("open-noexec-ask-false");
    let target = fixture(&dir, "tool", &elf, 0o755);
    let opened = crate::runid::snapshot(&target).expect("the fixture is readable");
    let noexec = format!("1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:99 / {} rw,noexec - tmpfs tmpfs rw\n", dir.path().display());
    assert_eq!(super::open_snapshot(&target, &opened, false, &noexec, &[]).unwrap_err().code, crate::runfile::RUN_NOEXEC, "the in-process caller gets the noexec status");
}

// F3: an application uninstalled between the ask and the press answers its own exit, and nothing is launched.
#[test]
fn the_handler_button_answers_a_gone_application_without_launching() {
    let dir = crate::backend::testdir::TestDir::new("open-handler-gone");
    let app = fixture(&dir, "app.AppImage", &appimage_bytes(), 0o755);
    let share = handler_root(&dir, Some("Stub Manager"));
    let (path, log) = stub_gio(&dir);
    let id = crate::runid::capture(&app).expect("the identity is read");
    let line = format!("flea\n--open-handler\n{}\nflea-gone-entry.desktop\n{}\n{}\n{}\n{}\n{}", app.display(), id.dev, id.ino, id.size, id.mtime_s, id.mtime_ns);
    let env: &[(&str, &std::ffi::OsStr)] = &[("XDG_DATA_HOME", share.as_os_str()), ("XDG_DATA_DIRS", share.as_os_str())];
    let out = run_child_with("FLEA_TEST_DISPATCH", line.as_ref(), path, env);
    assert_eq!(out.status.code(), Some(crate::runfile::RUN_HANDLER_GONE), "a gone entry answers its own exit: {}", String::from_utf8_lossy(&out.stderr));
    assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("launch"), "and nothing was launched");
}

// F3 and R3: the handler button launches the named entry with the file through gio launch, argv only, and a swapped file launches nothing.
#[test]
fn the_handler_button_launches_the_named_entry_with_the_file() {
    let dir = crate::backend::testdir::TestDir::new("open-handler-launch");
    let app = fixture(&dir, "app.AppImage", &appimage_bytes(), 0o755);
    let share = handler_root(&dir, Some("Stub Manager"));
    let (path, log) = stub_gio(&dir);
    let id = crate::runid::capture(&app).expect("the identity is read");
    let line = |target: &Path| format!("flea\n--open-handler\n{}\nflea-stub.desktop\n{}\n{}\n{}\n{}\n{}", target.display(), id.dev, id.ino, id.size, id.mtime_s, id.mtime_ns);
    let env: &[(&str, &std::ffi::OsStr)] = &[("XDG_DATA_HOME", share.as_os_str())];
    let out = run_child_with("FLEA_TEST_DISPATCH", line(&app).as_ref(), path.clone(), env);
    assert_eq!(out.status.code(), Some(0), "the handler launched: {}", String::from_utf8_lossy(&out.stderr));
    let calls = std::fs::read_to_string(&log).expect("the stub logged");
    assert!(calls.contains(&format!("launch {} {}", share.join("applications/flea-stub.desktop").display(), app.display())), "gio launch named the entry and the file: {calls}");
    std::fs::write(&app, b"#!/bin/sh\ntouch swapped\n").expect("the file is swapped");
    std::fs::write(&log, b"").expect("the log is cleared");
    let out = run_child_with("FLEA_TEST_DISPATCH", line(&app).as_ref(), path, env);
    assert_eq!(out.status.code(), Some(crate::runfile::RUN_CHANGED), "a swapped file is refused");
    assert!(!std::fs::read_to_string(&log).unwrap_or_default().contains("launch"), "and nothing was launched");
}

// S1A-5: an empty notes.txt opens with text/plain's default through gio launch, never the zero-size type nothing claims; a non-empty one still goes to gio open.
#[test]
fn an_empty_file_opens_by_its_name_type() {
    if !std::fs::read_to_string("/usr/share/mime/globs2")
        .is_ok_and(|globs| globs.contains(":text/plain:*.txt"))
    {
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("open-empty-by-name");
    let empty = fixture(&dir, "notes.txt", b"", 0o644);
    let share = handler_root(&dir, Some("Stub Editor"));
    let (path, log) = stub_gio(&dir);
    let env: &[(&str, &std::ffi::OsStr)] = &[
        ("XDG_DATA_HOME", share.as_os_str()),
        ("FLEA_STUB_TYPE", "application/x-zerosize".as_ref()),
        ("FLEA_STUB_CLAIMED", "text/plain".as_ref()),
        ("FLEA_STUB_HANDLER", "flea-stub.desktop".as_ref()),
    ];
    let out = run_child_with("FLEA_TEST_OPEN_ASK", empty.as_os_str(), path.clone(), env);
    assert_eq!(
        out.status.code(),
        Some(0),
        "the text default took it: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains(r#""ask""#),
        "no Open with was asked for"
    );
    let calls = std::fs::read_to_string(&log).expect("the stub logged");
    assert!(
        calls.contains(&format!(
            "launch {} {}",
            share.join("applications/flea-stub.desktop").display(),
            empty.display()
        )),
        "gio launch named the text default: {calls}"
    );
    assert!(
        !calls.contains(&format!("open {}", empty.display())),
        "gio open was never asked: {calls}"
    );
    let full = fixture(&dir, "full.txt", b"words\n", 0o644);
    std::fs::write(&log, b"").expect("the log is cleared");
    let out = run_child_with(
        "FLEA_TEST_OPEN_ASK",
        full.as_os_str(),
        path,
        &[("FLEA_STUB_OPEN", "0".as_ref())],
    );
    assert_eq!(out.status.code(), Some(0));
    assert!(
        std::fs::read_to_string(&log)
            .expect("the stub logged")
            .contains(&format!("open {}", full.display())),
        "a non-empty file still goes to gio open"
    );
}

// An empty file whose name has no type keeps the old route: gio open, then Open with when nothing claims it.
#[test]
fn an_empty_file_with_no_name_type_still_asks_open_with() {
    let dir = crate::backend::testdir::TestDir::new("open-empty-unnamed");
    let empty = fixture(&dir, "blob.zzzflea", b"", 0o644);
    let (path, log) = stub_gio(&dir);
    let out = run_child_with(
        "FLEA_TEST_OPEN_ASK",
        empty.as_os_str(),
        path,
        &[("FLEA_STUB_TYPE", "application/x-zerosize".as_ref())],
    );
    assert_eq!(out.status.code(), Some(crate::runfile::ASK_OPEN_WITH));
    assert!(
        !std::fs::read_to_string(&log)
            .expect("the stub logged")
            .contains("launch"),
        "nothing was launched"
    );
}

#[test]
fn a_raw_argument_resolves_to_its_own_file_and_never_its_lossy_twin() {
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::backend::testdir::TestDir::new("open-raw");
    let raw = dir.path().join(std::ffi::OsStr::from_bytes(b"col\xff"));
    let twin = dir.path().join("col\u{fffd}");
    std::fs::write(&raw, b"raw").unwrap();
    std::fs::write(&twin, b"twin").unwrap();
    assert_eq!(
        super::resolved(&raw.exact_text()),
        raw.canonicalize().ok(),
        "the raw text names the raw file"
    );
    assert_eq!(
        super::resolved(&twin.to_string_lossy()),
        twin.canonicalize().ok(),
        "the twin's own text still names the twin"
    );
}

#[path = "open_selection_tests.rs"]
mod selection_tests;

#[path = "open_fallback_tests.rs"]
mod fallback_tests;
