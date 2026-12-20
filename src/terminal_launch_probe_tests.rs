use super::*;
use crate::backend::testdir::TestDir;

fn probe_failure_is_reaped_and_falls_back(
    name: &str,
    body: &str,
    expected: io::ErrorKind,
    deadline: Duration,
) {
    let fixture = TestDir::new(name);
    let pid_file = fixture.join("probe.pid");
    let xdg = fixture.script(
        XDG,
        &format!("#!/bin/sh\nprintf '%s\\n' \"$$\" > \"${{2#--dir=}}/probe.pid\"\n{body}\n"),
    );
    let assert_reaped = || {
        let pid = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        assert!(!Path::new("/proc").join(pid.to_string()).exists());
    };
    let directory_arg = flag_with_path("--dir=", fixture.path());
    assert_eq!(
        probe_until(xdg.as_os_str(), &directory_arg, Instant::now() + deadline)
            .unwrap_err()
            .kind(),
        expected
    );
    assert_reaped();

    let payload = [OsString::from("literal command '$1'"), OsString::new()];
    std::fs::remove_file(&pid_file).unwrap();
    let launch = resolve_in(
        fixture.path(),
        &payload,
        XdgExec::Separator,
        Some(fixture.path().as_os_str()),
        None,
    );
    assert_eq!(
        launch.argv,
        [
            xdg.into_os_string(),
            directory_arg,
            "--".into(),
            payload[0].clone(),
            payload[1].clone(),
        ]
    );
    assert_reaped();
}

#[test]
fn a_probe_that_closes_stdout_but_keeps_running_is_killed_and_reaped() {
    probe_failure_is_reaped_and_falls_back(
        "terminal-probe-timeout",
        "exec 1>&-\nexec /usr/bin/sleep 60",
        io::ErrorKind::TimedOut,
        PROBE_TIMEOUT,
    );
}

#[test]
fn a_probe_over_the_stdout_limit_is_killed_and_reaped() {
    let body = format!(
        "printf '%0{}d' 0\nexec /usr/bin/sleep 60",
        MAX_PROBE_OUTPUT + 1
    );
    probe_failure_is_reaped_and_falls_back(
        "terminal-probe-oversize",
        &body,
        io::ErrorKind::InvalidData,
        Duration::from_secs(5),
    );
}

#[test]
fn a_probe_can_print_exactly_the_stdout_limit() {
    let fixture = TestDir::new("terminal-probe-exact-cap");
    let xdg = fixture.script(
        XDG,
        &format!("#!/bin/sh\nprintf '%0{}d' 0\n", MAX_PROBE_OUTPUT),
    );
    assert_eq!(
        probe_until(
            xdg.as_os_str(),
            &flag_with_path("--dir=", fixture.path()),
            Instant::now() + Duration::from_secs(5),
        )
        .unwrap()
        .len(),
        MAX_PROBE_OUTPUT
    );
}
