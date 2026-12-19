use std::process::Command;

#[test]
fn rejects_bad_flags_before_probing_hardware() {
    for args in [
        &["send", "--json", "--to", "peer"][..],
        &["send", "--to", "peer", "--", ""][..],
        &["receive", "--dir", "/tmp", "--audience", "public"][..],
        &["receive", "--accept"][..],
        &["doctor", "--json", "--json"][..],
        &["browse", "--seconds", "0"][..],
        &["radio", "up", "--for", "3601"][..],
        &["config", "set", "--json"][..],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}

#[test]
fn config_emits_one_status_object_and_persists_settings() {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"))
        .args([
            "config",
            "set",
            "--json",
            "--audience",
            "contacts",
            "--name",
            "Nearby Workstation",
        ])
        .env("HOME", dir.path())
        .env("XDG_CONFIG_HOME", dir.path())
        .env("XDG_RUNTIME_DIR", dir.path())
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            format!("unix:path={}/no-bus", dir.path().display()),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(status["event"], "status");
    assert_eq!(status["audience"], "contacts");
    assert_eq!(status["name"], "Nearby Workstation");
    let text = std::fs::read_to_string(dir.path().join("flea/airdrop.toml")).unwrap();
    assert!(text.contains("Nearby Workstation"));
}
