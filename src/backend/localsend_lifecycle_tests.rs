use super::localsendtext::{peer, transfer};
use super::process::spawn;
use super::{discovery, ephemeral, DEFAULT_PORT};
use crate::backend::testdir::TestDir;
use flea::ui_logic_send_share::localsend::NO_PEERS;
use std::time::{Duration, Instant};

const ESRCH: i32 = 3;
const LIFECYCLE_MARKER: &str = "FLEA_LOCALSEND_LIFECYCLE_PROBE";
const LIFECYCLE_TEST: &str =
    "backend::localsend::lifecycle::a_child_cli_does_not_outlive_its_parent";

#[test]
fn discovery_rejects_embedded_carriage_returns() {
    let dir = TestDir::new("localsend-framing");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
printf 'D x\rD Phone (203.0.113.9)\r (10.0.0.5)\n'
printf '%s\n' 'Error: Destination alias was not discovered' >&2
exit 1
"#,
    );
    let peers = discovery::discover(
        cli.to_str().unwrap(),
        ephemeral(DEFAULT_PORT).unwrap(),
        &Default::default(),
        Duration::from_secs(4),
    )
    .unwrap();
    assert!(peers.devices.is_empty(), "unexpected peers: {peers:?}");
    assert_eq!(peers.code, NO_PEERS);
}

#[test]
fn peer_rejects_control_characters_in_aliases() {
    for control in ['\r', '\x07', '\x7f'] {
        assert_eq!(peer(&format!("D My{control}Phone (203.0.113.9)")), None);
    }
    assert_eq!(peer("D Phone\r (203.0.113.9)"), None);
}

#[test]
fn transfer_rejects_control_characters_in_terminal_events_and_progress() {
    for control in ['\r', '\x07', '\x7f'] {
        assert_eq!(
            transfer(&format!("S Pho{control}ne: Declined"), "Phone"),
            None
        );
        assert_eq!(
            transfer(&format!("S Phone [##--] 1{control} MB / 4 MB"), "Phone"),
            None
        );
    }
}

// Field 3 (state) and field 22 (start time) of /proc/pid/stat, split after the last ')' so a comm cannot shift them.
// Sample input: "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 ..." -> ("S", 9876543).
fn proc_stat(pid: i32) -> Option<(String, u64)> {
    let stat = match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(ESRCH) => {
            return None
        }
        other => {
            other.unwrap_or_else(|e| panic!("pid {pid} exists but its stat is unreadable: {e}"))
        }
    };
    let mut fields = stat
        .rsplit(')')
        .next()
        .expect("a stat tail")
        .split_whitespace();
    let state = fields.next().expect("a stat state").to_string();
    Some((
        state,
        fields
            .nth(18)
            .expect("a stat start time")
            .parse()
            .expect("a numeric start time"),
    ))
}

// A reused pid has another start time and a zombie waits to be reaped, so neither is a CLI that survived.
fn child_running(pid: i32, start: u64) -> bool {
    proc_stat(pid).is_some_and(|(state, began)| state != "Z" && began == start)
}

#[test]
fn a_live_pid_with_another_start_time_is_not_the_child() {
    let mut sleeper = std::process::Command::new("sleep")
        .arg("5")
        .spawn()
        .expect("a sleep");
    let pid = sleeper.id() as i32;
    let start = proc_stat(pid).expect("the sleep's stat").1;
    let (other, own) = (child_running(pid, start + 1), child_running(pid, start));
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert!(
        !other,
        "a live pid with another start time was read as the child"
    );
    assert!(
        own,
        "a live pid with its own start time was not read as the child"
    );
}

// The probe ends with a stand-in behind, like a killed backend; only PDEATHSIG can end the HUP-ignoring child.
#[test]
fn a_child_cli_does_not_outlive_its_parent() {
    if let Some(marker) = std::env::var_os(LIFECYCLE_MARKER) {
        let marker = std::path::PathBuf::from(marker);
        let ready = marker.with_extension("ready");
        let child = spawn(
            "/bin/sh",
            DEFAULT_PORT,
            &[
                "-c".to_string(),
                "trap '' HUP; : > \"$1\"; exec sleep 600".to_string(),
                "localsend-life".to_string(),
                ready.to_string_lossy().into_owned(),
            ],
        )
        .expect("the probe starts a stand-in CLI");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !ready.exists() {
            assert!(
                Instant::now() < deadline,
                "the stand-in never armed its HUP ignore"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let start = proc_stat(child.id() as i32).expect("the stand-in's stat").1;
        std::fs::write(&marker, format!("{} {}", child.id(), start))
            .expect("the probe writes its child's identity");
        // The stand-in must outlive this probe, so its handle is relinquished rather than reaped.
        std::mem::forget(child);
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("localsend-life");
    let marker = dir.path().join("child.id");
    let out = std::process::Command::new(
        std::env::current_exe().expect("a test binary knows its own path"),
    )
    .args(["--exact", "--test-threads=1", "--nocapture", LIFECYCLE_TEST])
    .env(LIFECYCLE_MARKER, &marker)
    .output()
    .expect("the test binary re-executes");
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "the probe child failed: {}", report);
    // Renaming the test would filter the child to nothing and exit 0, so it has to say it ran one.
    assert!(
        report.contains("1 passed"),
        "the probe child ran no test: {}",
        report
    );
    let identity = std::fs::read_to_string(&marker).expect("the probe wrote its child's identity");
    let (pid, start) = identity.split_once(' ').expect("a pid and a start time");
    let (pid, start): (i32, u64) = (
        pid.parse().expect("a pid"),
        start.trim().parse().expect("a start time"),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while child_running(pid, start) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    // Only the pid that started at `start` is killed, so a reused pid is never touched.
    if child_running(pid, start) {
        let _ = std::process::Command::new("kill")
            .arg("-9")
            .arg(pid.to_string())
            .status();
        let killed = Instant::now() + Duration::from_secs(5);
        while child_running(pid, start) && Instant::now() < killed {
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("a CLI survived the backend's death: pid {pid}");
    }
}
