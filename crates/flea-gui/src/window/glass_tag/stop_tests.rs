//! Regression tests for bounded glass-tag shutdown under wedged and active Hyprland rules.
use super::*;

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
