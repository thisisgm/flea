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
            "--dir",
            "/tmp/airdrop-inbox",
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
    assert_eq!(status["configured_dir"], "/tmp/airdrop-inbox");
    assert_eq!(status["name"], "Nearby Workstation");
    let text = std::fs::read_to_string(dir.path().join("flea/airdrop.toml")).unwrap();
    assert!(text.contains("Nearby Workstation"));
}

#[test]
fn stopping_a_receiver_contacts_its_runtime_socket() {
    use std::os::unix::net::UnixListener;
    let runtime = tempfile::tempdir().unwrap();
    let socket = runtime.path().join("flea-airdrop-receiver.sock");
    let listener = UnixListener::bind(socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"))
        .args(["receive", "stop", "--json"])
        .env("XDG_RUNTIME_DIR", runtime.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    let event: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(event["event"], "receiver_state");
    assert!(listener.accept().is_ok());
}
