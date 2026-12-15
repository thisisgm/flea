use super::process::Process;
use super::session::patience;
use super::stop::Stop;
use super::tests::{config, ECHO};
use super::Runtime;
use crate::backend::testdir::TestDir;
use crate::forkjail::POLLIN;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait_until(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

#[test]
fn an_idle_worker_sleeps_until_asked_or_until_its_idle_deadline() {
    let idle = Duration::from_secs(30);
    assert_eq!(patience(false, idle, Duration::ZERO), None);
    assert_eq!(
        patience(true, idle, Duration::from_secs(12)),
        Some(Duration::from_secs(18))
    );
    assert_eq!(
        patience(true, idle, Duration::from_secs(31)),
        Some(Duration::ZERO)
    );
}

#[test]
fn a_pipe_wait_sleeps_to_its_deadline_and_ends_at_once_on_stop() {
    let (quiet, _held) = UnixStream::pair().unwrap();
    let stop = Arc::new(Stop::new());
    let started = Instant::now();
    stop.wait(
        quiet.as_raw_fd(),
        POLLIN,
        started + Duration::from_millis(150),
    );
    assert!(started.elapsed() >= Duration::from_millis(150));
    let ringer = stop.clone();
    let bell = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        ringer.set();
    });
    let started = Instant::now();
    stop.wait(quiet.as_raw_fd(), POLLIN, started + Duration::from_secs(20));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(stop.is_set());
    bell.join().unwrap();
}

#[test]
fn an_exited_plugin_stays_unreaped_until_its_group_is_signalled() {
    let dir = TestDir::new("plugin-unreaped");
    let script = "#!/bin/sh\nread hello\nprintf '%s\\n' '{\"op\":\"ready\"}'\nexit 0\n";
    let stop = Stop::new();
    let mut process = Process::start(&config(&dir, script), &stop).unwrap();
    let pid = process.id();
    assert!(wait_until(|| process.exited()));
    // The zombie keeps the pid, so the group kill in Drop cannot reach a recycled process.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    assert!(stat.contains(") Z "), "{stat}");
    drop(process);
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
}

#[test]
fn a_live_child_exit_is_noticed_before_the_idle_deadline() {
    let dir = TestDir::new("plugin-exit-notice");
    let script = format!(
        "#!/bin/sh\necho $$ >> '{}/starts'\nread hello\nprintf '%s\\n' '{{\"op\":\"ready\"}}'\nsleep 0.3\nexit 0\n",
        dir.path().display()
    );
    let mut config = config(&dir, &script);
    config.idle_timeout = Duration::from_secs(60);
    let runtime = Runtime::new(config);
    runtime.ensure_ready().unwrap();
    let pid = std::fs::read_to_string(dir.join("starts")).unwrap();
    assert!(wait_until(
        || runtime.failure().as_deref() == Some("plugin exited")
    ));
    assert!(wait_until(
        || !Path::new(&format!("/proc/{}", pid.trim())).exists()
    ));
    assert!(!runtime.is_stopped());
}

#[test]
fn a_live_idle_child_is_stopped_at_its_idle_deadline_and_restarts_on_demand() {
    let dir = TestDir::new("plugin-idle-deadline");
    let script = format!(
        "#!/bin/sh\necho $$ >> '{}/starts'\n{}",
        dir.path().display(),
        ECHO.trim_start_matches("#!/bin/sh\n")
    );
    let mut config = config(&dir, &script);
    config.idle_timeout = Duration::from_millis(300);
    let runtime = Runtime::new(config);
    runtime.ensure_ready().unwrap();
    let started = Instant::now();
    let pid = std::fs::read_to_string(dir.join("starts")).unwrap();
    assert!(wait_until(
        || !Path::new(&format!("/proc/{}", pid.trim())).exists()
    ));
    assert!(started.elapsed() >= Duration::from_millis(250));
    assert!(runtime.failure().is_none());
    runtime.ensure_ready().unwrap();
    let starts = std::fs::read_to_string(dir.join("starts")).unwrap();
    assert_eq!(starts.lines().count(), 2);
}
