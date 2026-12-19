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
fn audience_only_config_keeps_the_folder_available_to_receiver_status() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("flea");
    std::fs::create_dir(&config).unwrap();
    let path = config.join("airdrop.toml");
    std::fs::write(&path, "dir = \"/tmp/airdrop-inbox\"\n").unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"))
            .args(args)
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path())
            .env("XDG_RUNTIME_DIR", dir.path())
            .env(
                "DBUS_SYSTEM_BUS_ADDRESS",
                format!("unix:path={}/no-bus", dir.path().display()),
            )
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };

    let status = run(&["config", "set", "--audience", "contacts", "--json"]);
    assert_eq!(status["audience"], "contacts");
    assert_eq!(status["configured_dir"], "/tmp/airdrop-inbox");
    let receiver = run(&["status", "--receiver-only", "--json"]);
    assert_eq!(receiver["receiving"], false);
    assert_eq!(receiver["configured_dir"], "/tmp/airdrop-inbox");
}

#[test]
fn stopping_a_receiver_waits_for_its_runtime_lock() {
    standalone_stop(Some(Ok(())));
}

#[test]
fn stopping_a_receiver_reports_wifi_restoration_failure() {
    standalone_stop(Some(Err("could not restore Wi-Fi")));
}

#[test]
fn stopping_a_receiver_accepts_a_peer_close_after_lock_release() {
    standalone_stop(None);
}

fn standalone_stop(reply: Option<Result<(), &str>>) {
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let runtime = tempfile::tempdir().unwrap();
    let lock = std::fs::File::create(runtime.path().join("flea-airdrop-receiver.lock")).unwrap();
    lock.lock().unwrap();
    let socket = runtime.path().join("flea-airdrop-receiver.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut stop = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"))
        .args(["receive", "stop", "--json"])
        .env("XDG_RUNTIME_DIR", runtime.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut client = loop {
        match listener.accept() {
            Ok((client, _)) => break client,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(Instant::now() < deadline && stop.try_wait().unwrap().is_none());
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("{error}"),
        }
    };
    if let Some(reply) = reply {
        let report = match reply {
            Ok(()) => serde_json::json!({"state":"stopped"}),
            Err(reason) => serde_json::json!({"state":"failed","reason":reason}),
        };
        client.write_all(report.to_string().as_bytes()).unwrap();
    }
    drop(client);
    drop(listener);
    std::fs::remove_file(socket).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        stop.try_wait().unwrap().is_none(),
        "the receiver still holds its lock"
    );
    drop(lock);
    let out = stop.wait_with_output().unwrap();
    let event: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    if let Some(Err(reason)) = reply {
        assert_eq!(out.status.code(), Some(3));
        assert_eq!(event["event"], "failed");
        assert_eq!(event["reason"], reason);
    } else {
        assert_eq!(out.status.code(), Some(0), "{:?}", out.stderr);
        assert_eq!(event["state"], "stopped");
    }
}
