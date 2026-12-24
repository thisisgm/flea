//! Regression tests for bounded glass-tag shutdown under wedged and active Hyprland rules.
use super::*;
use std::time::Instant;

#[test]
fn stop_within_returns_before_a_wedged_pass_releases_the_gate() {
    let dir = crate::dirwake::tests::scratch("glass-stop-within");
    let tagger = Tagger::new(
        std::process::id(),
        OsString::from("false"),
        Sources::under(dir.path(), dir.path()),
    );
    let held = tagger.pass_gate.lock().unwrap();
    let started = std::time::Instant::now();
    assert!(
        !tagger.stop_within(Duration::from_millis(60)),
        "a wedged pass must time out instead of blocking exit"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "bounded stop returned promptly"
    );
    drop(held);
    assert!(
        tagger.stop_within(Duration::from_secs(2)),
        "once the pass finishes, bounded stop completes"
    );
}

#[test]
fn stop_within_runs_exit_rule_when_ruled_is_active() {
    let dir = crate::dirwake::tests::scratch("glass-stop-exit-rule");
    let log = dir.path().join("hyprctl.log");
    let script = dir.path().join("hyprctl");
    let body = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\necho ok\n",
        log.display()
    );
    flea::executable_file::write(&script, body.as_bytes(), 0o700).unwrap();

    let tagger = Tagger::new(
        std::process::id(),
        script.into_os_string(),
        Sources::under(dir.path(), dir.path()),
    );
    tagger.lock().ruled = Some(true);
    assert!(
        tagger.stop_within(Duration::from_secs(2)),
        "active rule cleanup completes within timeout"
    );
    assert_eq!(
        tagger.lock().ruled,
        Some(false),
        "successful exit rule clears ruled ownership"
    );
    let calls = std::fs::read_to_string(&log).expect("fake hyprctl received exit rule");
    let lines: Vec<&str> = calls.lines().collect();
    assert_eq!(lines.first().copied(), Some("eval"));
    assert_eq!(lines.get(1).copied(), Some("--"));
    assert!(
        calls.contains(&lua_exit_rule(std::process::id())),
        "hyprctl eval did not receive the expected exit rule: {calls}"
    );
}

#[test]
fn non_omarchy_sessions_and_invalid_signatures_are_skipped() {
    use super::super::events::{event_socket, omarchy_present_for};
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = crate::dirwake::tests::scratch("glass-omarchy-gate");
    let home = dir.path().join("home");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    assert!(!omarchy_present_for(
        Some(home.as_os_str()),
        Some(state.as_os_str())
    ));
    std::fs::create_dir_all(home.join(".local/state/omarchy")).unwrap();
    assert!(omarchy_present_for(
        Some(home.as_os_str()),
        Some(state.as_os_str())
    ));

    let runtime = Some(OsStr::new("/run/user/1000"));
    assert_eq!(
        event_socket(runtime, Some(OsStr::new("valid_sig"))),
        Some(PathBuf::from("/run/user/1000/hypr/valid_sig/.socket2.sock"))
    );
    for bad in [
        OsStr::new(""),
        OsStr::new("."),
        OsStr::new(".."),
        OsStr::new("../escape"),
        OsStr::new("a/b"),
        OsStr::from_bytes(b"a\0b"),
    ] {
        assert_eq!(event_socket(runtime, Some(bad)), None, "{bad:?}");
    }
}

#[test]
fn stalled_hyprctl_times_out_and_is_reaped() {
    let dir = crate::dirwake::tests::scratch("glass-stalled-hyprctl");
    let pid_file = dir.path().join("pid");
    let script = dir.path().join("hyprctl");
    let body = format!(
        "#!/bin/sh\necho $$ > '{}'\nexec sleep 30\n",
        pid_file.display()
    );
    flea::executable_file::write(&script, body.as_bytes(), 0o700).unwrap();

    let tagger = Tagger::new(
        std::process::id(),
        script.into_os_string(),
        Sources::under(dir.path(), dir.path()),
    )
    .with_timeout(Duration::from_secs(1));
    let started = Instant::now();
    tagger.pass();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "stalled hyprctl must time out promptly"
    );
    let pid = std::fs::read_to_string(&pid_file).expect("stalled helper recorded pid");
    assert!(
        !std::path::Path::new("/proc").join(pid.trim()).exists(),
        "stalled hyprctl process was not reaped"
    );
}
