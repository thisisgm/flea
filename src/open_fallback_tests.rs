//! Without the gio tool the opener falls back to xdg-open, with Flea's own driver environment taken back.
use super::*;

// A stub xdg-open that logs its arguments and the driver variables it was handed.
fn stub_xdg_open(dir: &crate::backend::testdir::TestDir, bin: &str) -> PathBuf {
    let log = dir.path().join("xdg-open.log");
    let stub = format!(
        "#!/bin/sh\necho \"xdg-open $* pin=${{FLEA_VK_PIN-unset}} disable=${{FLEA_VK_DISABLE-unset}} drivers=${{VK_DRIVER_FILES-unset}}\" >> \"{}\"\nexit 0\n",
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
    std::os::unix::fs::symlink(timeout, dir.path().join("only/timeout")).expect("timeout is linked");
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
        format!("xdg-open {} pin=unset disable=unset drivers=unset", file.display()),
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
        let env: [(&str, &std::ffi::OsStr); 1] = [("FLEA_STUB_OPEN", status.as_ref())];
        run_child_with("FLEA_TEST_OPEN", file.as_os_str(), path.clone(), &env);
        let calls = std::fs::read_to_string(&gio).expect("the stub logged");
        assert!(calls.contains(&format!("open {}", file.display())), "gio open ran: {calls}");
        assert!(!log.exists(), "gio answered {status}, so xdg-open was never asked");
    }
}
