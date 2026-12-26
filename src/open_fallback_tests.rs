//! Without the gio tool the opener falls back to xdg-open, with Flea's own driver environment taken back.
use super::*;

// A stub xdg-open that logs its arguments and the driver variables it was handed.
fn stub_xdg_open(dir: &crate::backend::testdir::TestDir, bin: &str) -> PathBuf {
    let log = dir.path().join("xdg-open.log");
    let stub = format!(
        "#!/bin/sh\necho \"xdg-open $* pin=${{FLEA_VK_PIN-unset}} disable=${{FLEA_VK_DISABLE-unset}} drivers=${{VK_DRIVER_FILES-unset}} select=${{NODEVICE_SELECT-unset}}${{FLEA_NODEVICE_SELECT-unset}}\" >> \"{}\"\nexit 0\n",
        log.display()
    );
    dir.executable(&format!("{bin}/xdg-open"), stub.as_bytes(), 0o755);
    log
}

fn pinned() -> Vec<(&'static str, &'static std::ffi::OsStr)> {
    vec![
        ("FLEA_VK_PIN", "1".as_ref()),
        ("VK_DRIVER_FILES", "/pinned/icd.json".as_ref()),
        ("FLEA_VK_DISABLE", "nvidia_icd.json".as_ref()),
        ("VK_LOADER_DRIVERS_DISABLE", "nvidia_icd.json".as_ref()),
        ("NODEVICE_SELECT", "1".as_ref()),
        ("FLEA_NODEVICE_SELECT", "1".as_ref()),
    ]
}

#[test]
fn a_missing_gio_falls_back_to_xdg_open_with_a_clean_environment() {
    let dir = crate::backend::testdir::TestDir::new("open-xdg-fallback");
    let file = fixture(&dir, "notes.txt", b"words\n", 0o644);
    std::fs::create_dir(dir.path().join("only")).expect("the stub dir is made");
    let log = stub_xdg_open(&dir, "only");
    // The PATH holds xdg-open and the harness's timeout alone, as on a system without the gio tool.
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, dir.path().join("only/timeout"))
        .expect("timeout is linked");
    let path = dir.path().join("only").into_os_string();
    let out = run_child_with("FLEA_TEST_OPEN_ASK", file.as_os_str(), path, &pinned());
    assert_eq!(
        out.status.code(),
        Some(0),
        "xdg-open took the file: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let calls = std::fs::read_to_string(&log).expect("xdg-open was asked");
    assert_eq!(
        calls.trim_end(),
        format!(
            "xdg-open {} pin=unset disable=unset drivers=unset select=unsetunset",
            file.display()
        ),
        "the fallback opens the file once, without Flea's own driver pin"
    );
}

#[test]
fn a_present_gio_keeps_the_open_and_never_asks_xdg_open() {
    let dir = crate::backend::testdir::TestDir::new("open-xdg-unused");
    let file = fixture(&dir, "notes.txt", b"words\n", 0o644);
    let (path, gio) = stub_gio(&dir);
    let log = stub_xdg_open(&dir, "bin");
    for status in ["0", "1"] {
        let _ = std::fs::remove_file(&gio);
        let env: [(&str, &std::ffi::OsStr); 1] = [("FLEA_STUB_OPEN", status.as_ref())];
        let out = run_child_with("FLEA_TEST_OPEN", file.as_os_str(), path.clone(), &env);
        let expected = if status == "0" {
            0
        } else {
            super::super::FAILED
        };
        assert_eq!(
            out.status.code(),
            Some(expected),
            "gio answered {status}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let calls = std::fs::read_to_string(&gio).unwrap_or_default();
        assert!(
            calls.contains(&format!("open {}", file.display())),
            "gio open ran: {calls}"
        );
        assert!(
            !log.exists(),
            "gio answered {status}, so xdg-open was never asked"
        );
    }
}

#[test]
fn a_slow_xdg_open_hands_off_without_waiting_for_the_application() {
    let dir = crate::backend::testdir::TestDir::new("open-xdg-slow");
    let file = fixture(&dir, "notes.txt", b"words\n", 0o644);
    std::fs::create_dir(dir.path().join("only")).expect("the stub dir is made");
    let timeout = flea::runtime_program::find("timeout".as_ref()).expect("timeout is installed");
    std::os::unix::fs::symlink(timeout, dir.path().join("only/timeout"))
        .expect("timeout is linked");
    let sleep = flea::runtime_program::find("sleep".as_ref()).expect("sleep is installed");
    let pidfile = dir.path().join("xdg-open.pid");
    let stub = format!(
        "#!/bin/sh\necho $$ > \"{}\"\nexec \"{}\" 30\n",
        pidfile.display(),
        sleep.display()
    );
    dir.executable("only/xdg-open", stub.as_bytes(), 0o755);
    let path = dir.path().join("only").into_os_string();
    let started = std::time::Instant::now();
    let out = run_child_with("FLEA_TEST_OPEN_ASK", file.as_os_str(), path, &pinned());
    let elapsed = started.elapsed();
    let pid = std::fs::read_to_string(&pidfile).expect("the slow stub recorded its pid");
    let _ = std::process::Command::new("kill").arg(pid.trim()).status();
    assert_eq!(
        out.status.code(),
        Some(0),
        "a running xdg-open is a successful handoff: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "flea --open returned after {elapsed:?}, not when the stub exits"
    );
}

#[test]
fn open_with_drops_flea_vulkan_environment_and_keeps_operator_settings() {
    let dir = crate::backend::testdir::TestDir::new("open-with-vk-env");
    let file = fixture(&dir, "notes.txt", b"words\n", 0o644);
    let desktop = fixture(
        &dir,
        "editor.desktop",
        b"[Desktop Entry]\nName=Editor\nExec=editor %F\n",
        0o644,
    );
    let log = dir.path().join("gio-launch.log");
    dir.dir("bin");
    let stub = format!(
        "#!/bin/sh\necho \"pin=${{FLEA_VK_PIN-unset}} drivers=${{VK_DRIVER_FILES-unset}} icd=${{VK_ICD_FILENAMES-unset}} disable=${{VK_LOADER_DRIVERS_DISABLE-unset}} dmark=${{FLEA_VK_DISABLE-unset}} select=${{NODEVICE_SELECT-unset}} smark=${{FLEA_NODEVICE_SELECT-unset}}\" >> \"{}\"\nexit 0\n",
        log.display()
    );
    dir.executable("bin/gio", stub.as_bytes(), 0o755);
    let mut path = dir.path().join("bin").into_os_string();
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    let arg = format!("{}\n{}", desktop.display(), file.display());
    let mut flea_owned = pinned();
    flea_owned.push(("VK_ICD_FILENAMES", "/pinned/icd.json".as_ref()));
    flea_owned.push(("FLEA_NO_SYSTEMD_SCOPE", "1".as_ref()));
    let out = run_child_with("FLEA_TEST_OPEN_WITH", arg.as_ref(), path.clone(), &flea_owned);
    assert_eq!(
        out.status.code(),
        Some(0),
        "open with succeeded: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let operator_owned = [
        ("VK_DRIVER_FILES", "/operator/icd.json".as_ref()),
        ("VK_LOADER_DRIVERS_DISABLE", "operator_icd.json".as_ref()),
        ("FLEA_VK_DISABLE", "nvidia_icd.json".as_ref()),
        ("NODEVICE_SELECT", "0".as_ref()),
        ("FLEA_NODEVICE_SELECT", "1".as_ref()),
        ("FLEA_NO_SYSTEMD_SCOPE", "1".as_ref()),
    ];
    let out = run_child_with("FLEA_TEST_OPEN_WITH", arg.as_ref(), path, &operator_owned);
    assert_eq!(
        out.status.code(),
        Some(0),
        "open with operator env succeeded: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<String> = std::fs::read_to_string(&log)
        .expect("gio launch ran")
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(
        lines,
        [
            "pin=unset drivers=unset icd=unset disable=unset dmark=unset select=unset smark=unset",
            "pin=unset drivers=/operator/icd.json icd=unset disable=operator_icd.json dmark=unset select=0 smark=unset",
        ]
    );
}

// An unreadable file is still there, so the sentence must not say that it is gone.
#[test]
fn a_file_that_cannot_be_read_is_not_called_gone() {
    use std::os::unix::fs::PermissionsExt;

    let dir = crate::backend::testdir::TestDir::new("open-unreadable");
    let path = dir.path().join("secret.txt");
    std::fs::write(&path, b"kept").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&path).is_ok() {
        return;
    }
    let refusal = crate::open::open(&path.to_string_lossy()).unwrap_err();
    assert_eq!((refusal.code, refusal.key), (crate::open::FAILED, "tui.model.could_not_open_selected_file"));
}
