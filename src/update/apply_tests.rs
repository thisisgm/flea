use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn missing_update_terminal_has_a_distro_neutral_error() {
    let root = TestDir::new("missing-update-terminal");
    assert_eq!(
        spawn_update_terminal(Command::new(root.join("terminal"))).unwrap_err(),
        "could not open the terminal for the package update",
    );
}

#[test]
fn update_terminal_reports_missing_package_before_exiting() {
    let root = TestDir::new("update-terminal-guard");
    let work = workdir::WorkDir::new(root.path()).unwrap();
    let output = Command::new("sh")
        .args(["-c", INSTALL_IN_TERMINAL, "flea-update"])
        .arg(work.path())
        .arg(work.path().join("missing.pkg.tar.zst"))
        .arg(work.marker())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("downloaded package is missing"));
}

#[test]
fn update_pacman_arguments_keep_paths_as_one_literal_argument() {
    let path = Path::new("/var/tmp/cache dir/flea; value.pkg.tar.zst");
    assert_eq!(
        pacman_args(Some(path), false),
        [PACMAN, "-U", "--noconfirm", path.to_str().unwrap()]
    );
    assert_eq!(
        pacman_args(None, true),
        [PACMAN, "-S", "--noconfirm", "--ask", "4", "flea"]
    );
}

#[test]
fn update_polkit_fallback_refuses_to_retry_a_denied_transaction() {
    let root = TestDir::new("update-polkit");
    let package = root.join("flea nightly.pkg.tar.zst");
    let args = pacman_args(Some(&package), true);
    let calls = root.join("fallback");
    for (code, stderr, retry) in [
        (127, "Error getting authority: unavailable", true),
        (
            127,
            "Error executing command as another user: No authentication agent found.",
            true,
        ),
        (127, "Not authorized", false),
        (126, "Request dismissed", false),
        (
            1,
            "error: failed to init transaction (unable to lock database)",
            false,
        ),
    ] {
        let mut helper = Command::new("sh");
        helper.args([
            "-c",
            "printf '%s\\n' \"$1\" >&2; exit \"$2\"",
            "pkexec",
            stderr,
            &code.to_string(),
        ]);
        let outcome = install_package(helper, &args, |retry_args| {
            assert_eq!(retry_args, args);
            std::fs::write(&calls, "terminal").unwrap();
            Ok(Outcome::HandedOff)
        });
        if retry {
            assert!(matches!(outcome, Ok(Outcome::HandedOff)));
            assert_eq!(std::fs::read_to_string(&calls).unwrap(), "terminal");
            std::fs::remove_file(&calls).unwrap();
        } else {
            let reason = outcome.err().unwrap();
            assert!(reason.contains(stderr), "{reason}");
            assert!(reason.contains(&format!("exit status: {code}")), "{reason}");
            assert!(reason.contains(package.to_str().unwrap()), "{reason}");
            assert!(!calls.exists());
        }
    }
}

#[test]
fn update_terminal_uses_omarchy_flags_only_when_both_programs_resolve() {
    let root = TestDir::new("update-terminal-routing");
    let bin = root.dir("bin");
    let path = Some(bin.as_os_str());
    let payload = ["sudo".into(), "package with spaces".into()];
    let command = || update_terminal_command(root.path(), &payload, path, None);

    let xdg = root.script("bin/xdg-terminal-exec", "#!/bin/sh\nexit 1\n");
    let dir_arg = format!("--dir={}", root.path().display());
    let standalone = command();
    assert_eq!(standalone.get_program(), xdg.as_os_str());
    assert!(standalone.get_args().eq([
        OsStr::new(&dir_arg),
        OsStr::new("--"),
        &payload[0],
        &payload[1],
    ]));

    root.script("bin/omarchy-menu", "#!/bin/sh\nexit 1\n");
    let omarchy = command();
    assert_eq!(omarchy.get_program(), xdg.as_os_str());
    assert!(omarchy.get_args().eq([
        OsStr::new("--app-id=org.omarchy.terminal"),
        OsStr::new("--title=Flea"),
        OsStr::new("-e"),
        &payload[0],
        &payload[1],
    ]));

    std::fs::remove_file(xdg).unwrap();
    let fallback = root.script("bin/xterm", "#!/bin/sh\nexit 1\n");
    let generic = command();
    assert_eq!(generic.get_program(), fallback.as_os_str());
    assert_eq!(generic.get_current_dir(), Some(root.path()));
    assert!(generic.get_args().eq([OsStr::new("-e"), &payload[0], &payload[1]]));
}
