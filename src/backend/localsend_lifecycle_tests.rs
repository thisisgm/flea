use super::localsendtext::{peer, transfer};
use super::process::spawn;
use super::{discovery, DEFAULT_PORT};
use crate::backend::testdir::TestDir;
use flea::ui_logic_send_share::localsend::NO_PEERS;
use std::io::Read;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

const ESRCH: i32 = 3;
const SIGKILL: i32 = 9;
const LIFECYCLE_MARKER: &str = "FLEA_LOCALSEND_LIFECYCLE_PROBE";
const LIFECYCLE_TEST: &str =
    "backend::localsend::lifecycle::a_child_cli_does_not_outlive_its_parent";
const READY_WAIT: Duration = Duration::from_secs(5);
const EXIT_WAIT: Duration = Duration::from_secs(5);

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
    let peers = discovery::discover_from(
        cli.to_str().unwrap(),
        DEFAULT_PORT,
        DEFAULT_PORT,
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
// Sample input: "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n" -> ("S", 9876543).
fn parse_proc_stat(stat: &str) -> Result<(String, u64), String> {
    if !stat.ends_with('\n') {
        return Err(format!(
            "truncated /proc stat missing trailing newline: {stat:?}"
        ));
    }
    let (_, after_paren) = stat
        .rsplit_once(')')
        .ok_or_else(|| format!("malformed /proc stat missing closing comm paren: {stat:?}"))?;
    let tail = after_paren.strip_prefix(' ').ok_or_else(|| {
        format!("malformed /proc stat missing space after comm paren: {stat:?}")
    })?;
    let fields: Vec<&str> = tail.split_ascii_whitespace().collect();
    if fields.len() < 21 {
        return Err(format!(
            "truncated /proc stat missing required fields: {stat:?}"
        ));
    }
    let state = fields[0];
    let b = state.as_bytes();
    if b.len() != 1
        || !matches!(
            b[0],
            b'R' | b'S' | b'D' | b'Z' | b'T' | b't' | b'W' | b'X' | b'x' | b'K' | b'P' | b'I'
        )
    {
        return Err(format!("invalid /proc stat state {state:?}: {stat:?}"));
    }
    for (idx, field) in fields[1..19].iter().enumerate() {
        if field.parse::<i64>().is_err() && field.parse::<u64>().is_err() {
            return Err(format!(
                "non-numeric /proc stat field {} ({field:?}): {stat:?}",
                idx + 4
            ));
        }
    }
    let start = fields[19]
        .parse::<u64>()
        .map_err(|e| format!("non-numeric /proc stat start time {:?}: {e}", fields[19]))?;
    fields[20]
        .parse::<u64>()
        .map_err(|e| format!("non-numeric /proc stat vsize {:?}: {e}", fields[20]))?;
    Ok((state.to_string(), start))
}

fn read_proc_stat(path: &std::path::Path) -> Result<Option<(String, u64)>, String> {
    let stat = match std::fs::read_to_string(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound || e.raw_os_error() == Some(ESRCH) => {
            return Ok(None)
        }
        Err(e) => {
            return Err(format!(
                "{} exists but its stat is unreadable: {e}",
                path.display()
            ))
        }
        Ok(stat) => stat,
    };
    parse_proc_stat(&stat).map(Some)
}

fn proc_stat(pid: i32) -> Option<(String, u64)> {
    let path = std::path::PathBuf::from(format!("/proc/{pid}/stat"));
    read_proc_stat(&path).unwrap_or_else(|e| panic!("pid {pid}: {e}"))
}

fn wait_for_ready(child: &mut std::process::Child, stdout: &mut std::process::ChildStdout) {
    let deadline = Instant::now() + READY_WAIT;
    let mut line = Vec::new();
    let mut buf = [0u8; 64];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "the stand-in never armed its HUP ignore"
        );
        let timeout_ms = remaining.as_millis().min(200) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd: stdout.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: pfd points to a single valid pollfd structure for the child's stdout pipe.
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            panic!("poll on stand-in readiness pipe failed: {err}");
        }
        if ready == 0 {
            if let Ok(Some(status)) = child.try_wait() {
                panic!("the stand-in exited before arming HUP ignore: {status}");
            }
            continue;
        }
        match stdout.read(&mut buf) {
            Ok(0) => {
                let status = child.try_wait().ok().flatten();
                panic!("the stand-in closed stdout before arming HUP ignore: {status:?}");
            }
            Ok(n) => {
                line.extend_from_slice(&buf[..n]);
                if line.contains(&b'\n') {
                    assert_eq!(line, b"ready\n", "unexpected stand-in handshake: {line:?}");
                    return;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => panic!("reading stand-in readiness pipe failed: {err}"),
        }
    }
}

// A reused pid has another start time and a zombie waits to be reaped, so neither is a CLI that survived.
fn child_running(pid: i32, start: u64) -> bool {
    proc_stat(pid).is_some_and(|(state, began)| state != "Z" && began == start)
}

fn wait_for_child_exit(pid: i32, start: u64, bound: Duration) -> Result<(), String> {
    let deadline = Instant::now() + bound;
    while child_running(pid, start) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    // Only the pid that started at `start` is killed, so a reused pid is never touched.
    if child_running(pid, start) {
        match crate::procsignal::signal_process(pid, SIGKILL) {
            Ok(()) => {}
            Err(err) if err.raw_os_error() == Some(ESRCH) => {}
            Err(err) => {
                return Err(format!(
                    "a CLI survived the backend's death: pid {pid} (SIGKILL failed: {err})"
                ));
            }
        }
        let killed = Instant::now() + EXIT_WAIT;
        while child_running(pid, start) && Instant::now() < killed {
            std::thread::sleep(Duration::from_millis(25));
        }
        return Err(format!("a CLI survived the backend's death: pid {pid}"));
    }
    Ok(())
}

#[test]
fn malformed_or_truncated_proc_stat_fails_instead_of_reporting_absent() {
    assert_eq!(READY_WAIT, Duration::from_secs(5));
    assert_eq!(EXIT_WAIT, Duration::from_secs(5));

    let valid =
        "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n";
    assert_eq!(parse_proc_stat(valid), Ok(("S".to_string(), 9876543)));
    let zombie =
        "4242 (localsend) Z 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n";
    assert_eq!(parse_proc_stat(zombie), Ok(("Z".to_string(), 9876543)));

    let dir = TestDir::new("localsend-proc-stat");
    assert_eq!(read_proc_stat(&dir.path().join("absent")), Ok(None));

    for (name, bad) in [
        ("empty", ""),
        ("missing-paren", "4242 (localsend\n"),
        ("missing-state", "4242 (localsend)\n"),
        ("truncated", "4242 (localsend) S 4100 4242 4100 0 -1\n"),
        (
            "non-numeric-start",
            "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 nope 0\n",
        ),
        (
            "missing-state-with-tail",
            "4242 (local)send) 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
        ),
        (
            "missing-state-with-extra-tail",
            "4242 (local)send) 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0 0\n",
        ),
        (
            "mid-number-start",
            "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 987",
        ),
        (
            "start-without-trailing-field",
            "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543\n",
        ),
        (
            "missing-trailing-newline",
            "4242 (local)send) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0",
        ),
        (
            "invalid-multichar-state",
            "4242 (localsend) SZ 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
        ),
        (
            "missing-space-after-paren",
            "4242 (localsend)S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
        ),
        (
            "non-numeric-middle",
            "4242 (localsend) S 4100 nope 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 0\n",
        ),
        (
            "non-numeric-vsize",
            "4242 (localsend) S 4100 4242 4100 0 -1 4194560 812 0 0 0 3 1 0 0 20 0 4 0 9876543 nope\n",
        ),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, bad).expect("write malformed stat fixture");
        let res = read_proc_stat(&path);
        assert!(
            res.is_err(),
            "expected error for malformed stat {name}, got {res:?}"
        );
    }
}

#[test]
fn a_lingering_stand_in_past_the_exit_bound_fails_cleanly() {
    let mut sleeper = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .expect("a lingering sleep");
    let pid = sleeper.id() as i32;
    let start = proc_stat(pid).expect("the lingering sleep's stat").1;
    assert!(child_running(pid, start));
    let err = wait_for_child_exit(pid, start, Duration::from_millis(150))
        .expect_err("a stand-in that outlives the bound must fail");
    assert!(err.contains("survived"), "unexpected error: {err}");
    if let Some((state, began)) = proc_stat(pid) {
        assert_eq!((state.as_str(), began), ("Z", start));
    }
    assert!(
        !child_running(pid, start),
        "a killed zombie stand-in must not count as running"
    );
    let _ = sleeper.wait();
    assert!(!child_running(pid, start));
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
        let mut child = spawn(
            "/bin/sh",
            DEFAULT_PORT,
            &[
                "-c".to_string(),
                "trap '' HUP; printf 'ready\\n'; exec sleep 600".to_string(),
                "localsend-life".to_string(),
            ],
        )
        .expect("the probe starts a stand-in CLI");
        let mut stdout = child.stdout.take().expect("the stand-in has a stdout pipe");
        wait_for_ready(&mut child, &mut stdout);
        let start = proc_stat(child.id() as i32).expect("the stand-in's stat").1;
        std::fs::write(&marker, format!("{} {}", child.id(), start))
            .expect("the probe writes its child's identity");
        // The stand-in must outlive this probe, so its handle and pipe are relinquished rather than reaped.
        std::mem::forget(stdout);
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
    if let Err(msg) = wait_for_child_exit(pid, start, EXIT_WAIT) {
        panic!("{msg}");
    }
}
