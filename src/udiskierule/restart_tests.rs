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
