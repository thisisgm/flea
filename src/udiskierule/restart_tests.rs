// The restart step on a process list of the test's own, so a udiskie the builder runs changes nothing here.
use super::*;
use std::cell::Cell;

fn started(pid: u32) -> Running {
    Running { pid, ..omarchy() }
}

fn helper(home: &TestDir) -> String {
    let path = home.script("restart-app", "#!/bin/sh\nexit 0\n");
    path.to_str().expect("a UTF-8 sandbox").to_string()
}

fn proc_state(pid: i32) -> Option<u8> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    stat.rsplit_once(") ").and_then(|(_, rest)| rest.bytes().next())
}

fn proc_is_alive(state: Option<u8>) -> bool {
    matches!(state, Some(b) if !matches!(b, b'Z' | b'X' | b'x'))
}

#[test]
fn a_udiskie_that_does_not_come_back_fails_after_the_rule_is_written() {
    let home = TestDir::new("udiskierule-unreturned");
    let dir = home.join("udiskie");
    let running = [started(1)];
    let helper = helper(&home);
    let outcome = claim_for(&dir, true, &running).expect("claim");
    let failed = applied(outcome, || restart(&running, &helper, || vec![started(1)]))
        .expect_err("the same pid is no restart");
    assert!(failed.contains("udiskie did not come back from"), "{failed}");
    assert!(failed.ends_with("so start it again: udiskie --automount --no-notify --no-tray"), "{failed}");
    let config = fs::read_to_string(dir.join(YAML)).expect("the rule is written before the restart fails");
    assert_eq!(config, rule_text());
}

#[test]
fn a_udiskie_back_under_a_new_pid_is_a_finished_restart() {
    let home = TestDir::new("udiskierule-returned");
    let reads = Cell::new(0);
    let processes = || {
        reads.set(reads.get() + 1);
        vec![started(reads.get())]
    };
    assert_eq!(
        restart(&[started(1)], &helper(&home), processes),
        Ok(", and udiskie restarted".to_string())
    );
    assert_eq!(reads.get(), 2);
}

#[test]
fn another_udiskie_of_the_user_leaves_the_restart_to_them() {
    let home = TestDir::new("udiskierule-another");
    let helper = helper(&home);
    let handed = restart(&[started(1)], &helper, || vec![started(1), started(2)]).expect("no failure");
    assert!(handed.contains(RESTART_YOURSELF), "{handed}");
}

#[test]
fn restart_before_bounds_hung_helper_expired_deadline_and_poll_wait() {
    let home = TestDir::new("udiskierule-bounded");
    let marker = home.join("ran");
    let expired = home.script("expired", &format!("#!/bin/sh\n: > '{}'\n", marker.display()));
    let expired_str = expired.to_str().unwrap();
    let note = restart_before(&[started(1)], expired_str, || vec![started(1)], Instant::now()).unwrap();
    assert!(note.contains(RESTART_YOURSELF), "{note}");
    assert!(!marker.exists());

    let pid_file = home.join("hung.pid");
    let hung = home.script(
        "hung",
        &format!("#!/bin/sh\nsleep 30 & echo $! > '{}'\nwait\n", pid_file.display()),
    );
    let start = Instant::now();
    let err = restart_before(
        &[started(1)],
        hung.to_str().unwrap(),
        || vec![started(1)],
        start + Duration::from_millis(200),
    )
    .unwrap_err();
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    assert!(err.contains("timed out"), "{err}");
    let pid: i32 = fs::read_to_string(&pid_file).unwrap().trim().parse().expect("hung descendant pid");
    let wait = Instant::now();
    let mut state = proc_state(pid);
    while proc_is_alive(state) && wait.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
        state = proc_state(pid);
    }
    assert!(!proc_is_alive(state), "hung udiskie restarter descendant survived kill (state={state:?})");

    // Poll loop stops at a tight deadline well inside RESTART_WAIT (5 s).
    let fast = helper(&home);
    let poll_start = Instant::now();
    let poll_err = restart_before(
        &[started(1)],
        &fast,
        || vec![started(1)],
        poll_start + Duration::from_millis(150),
    )
    .unwrap_err();
    assert!(poll_start.elapsed() < Duration::from_secs(2), "{:?}", poll_start.elapsed());
    assert!(poll_err.contains("did not come back"), "{poll_err}");
}

#[test]
fn restart_before_succeeds_promptly_when_helper_spawns_background_daemon() {
    let home = TestDir::new("udiskierule-daemon-fds");
    let pid_file = home.join("daemon.pid");
    let daemon = home.script(
        "daemon-restart",
        &format!("#!/bin/sh\nsleep 30 &\necho $! > '{}'\nexit 0\n", pid_file.display()),
    );
    let reads = Cell::new(0);
    let processes = || {
        reads.set(reads.get() + 1);
        vec![started(reads.get())]
    };
    let start = Instant::now();
    let res = restart_before(
        &[started(1)],
        daemon.to_str().unwrap(),
        processes,
        start + Duration::from_secs(2),
    );
    let pid: i32 = fs::read_to_string(&pid_file)
        .unwrap_or_default()
        .trim()
        .parse()
        .expect("daemon pid recorded");
    let state = proc_state(pid);
    let alive = proc_is_alive(state);
    let _ = crate::procsignal::signal_process(pid, crate::forkjail::SIGKILL);
    assert_eq!(res, Ok(", and udiskie restarted".to_string()));
    assert_eq!(reads.get(), 2);
    assert!(start.elapsed() < Duration::from_millis(1500), "{:?}", start.elapsed());
    assert!(
        alive,
        "background udiskie daemon should stay alive after helper exits (state={state:?})"
    );
}

#[test]
fn restart_before_bounds_manual_display_command_without_truncating_helper_exec_args() {
    let home = TestDir::new("udiskierule-display-bound");
    let many = Running {
        pid: 1,
        args: vec!["--automount".to_string(); 1400],
        config: omarchy().config,
    };
    let manual = restart(&[many], "missing-omarchy-restart-app", || vec![started(1)]).unwrap();
    let shown = manual
        .split_once(RESTART_YOURSELF)
        .map(|(_, tail)| tail)
        .expect("manual restart command");
    assert!(shown.len() <= 1024, "len={}", shown.len());
    assert!(shown.starts_with("udiskie --automount"), "{shown}");
    assert!(shown.ends_with("..."), "{shown}");

    let mut utf8_arg = "a".repeat(1012);
    utf8_arg.push('\u{20AC}');
    utf8_arg.push_str("tail");
    let utf8_running = Running { pid: 1, args: vec![utf8_arg], config: omarchy().config };
    let utf8_manual = restart(&[utf8_running], "missing-omarchy-restart-app", || vec![started(1)]).unwrap();
    let utf8_shown = utf8_manual.split_once(RESTART_YOURSELF).unwrap().1;
    assert!(utf8_shown.len() <= 1024, "len={}", utf8_shown.len());
    assert!(utf8_shown.ends_with("...") && !utf8_shown.contains('\u{20AC}'), "{utf8_shown}");

    let count_file = home.join("argc.txt");
    let spy = home.script(
        "spy-restart",
        &format!("#!/bin/sh\nprintf '%s\\n' \"$#\" > '{}'\nexit 0\n", count_file.display()),
    );
    let many_exec = Running {
        pid: 1,
        args: vec!["--automount".to_string(); 1400],
        config: omarchy().config,
    };
    let reads = Cell::new(0);
    let res = restart(&[many_exec], spy.to_str().unwrap(), || {
        reads.set(reads.get() + 1);
        vec![started(reads.get())]
    });
    assert_eq!(res, Ok(", and udiskie restarted".to_string()));
    assert_eq!(fs::read_to_string(&count_file).unwrap().trim(), "1401");
}
