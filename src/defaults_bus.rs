use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BUSCTL_TIMEOUT: &str = "--timeout=2s";
const WAIT_LIMIT: Duration = Duration::from_millis(2500);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Debug, PartialEq, Eq)]
enum Reload {
    Unavailable,
    Done,
    Failed,
    TimedOut,
}

#[allow(dead_code)]
pub(super) fn reload_note(line: String) -> String {
    reload_note_before(line, Instant::now() + WAIT_LIMIT)
}

pub(super) fn reload_note_before(mut line: String, deadline: Instant) -> String {
    match reload_session_bus(deadline) {
        Reload::Unavailable | Reload::Done => return line,
        Reload::Failed => line.push_str(". Session bus reload failed."),
        Reload::TimedOut => line.push_str(". Session bus reload timed out."),
    }
    line.push_str(" Run busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig or log out and back in.");
    line
}

// The broker can cache file registrations until ReloadConfig.
fn reload_session_bus(deadline: Instant) -> Reload {
    let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    if !bus_available(address.as_deref(), runtime.as_deref()) {
        return Reload::Unavailable;
    }
    let limit = deadline
        .saturating_duration_since(Instant::now())
        .min(WAIT_LIMIT);
    if limit.is_zero() {
        return Reload::TimedOut;
    }
    reload_with(busctl_command(), dbus_send_command(), limit)
}

fn busctl_command() -> Command {
    let mut command = Command::new("busctl");
    command.args([
        "--user",
        BUSCTL_TIMEOUT,
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ReloadConfig",
    ]);
    command
}

fn dbus_send_command() -> Command {
    let mut command = Command::new("dbus-send");
    command.args([
        "--session",
        "--print-reply",
        "--dest=org.freedesktop.DBus",
        "--type=method_call",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus.ReloadConfig",
    ]);
    command
}

// Fall back to dbus-send on non-systemd systems where busctl is not installed.
fn reload_with(primary: Command, fallback: Command, limit: Duration) -> Reload {
    match try_wait_for_reload(primary, limit) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => wait_for_reload(fallback, limit),
        Err(_) => Reload::Failed,
        Ok(result) => result,
    }
}

fn bus_available(address: Option<&OsStr>, runtime: Option<&OsStr>) -> bool {
    address.is_some_and(|value| !value.is_empty())
        || runtime.filter(|dir| !dir.is_empty()).is_some_and(|dir| {
            fs::metadata(Path::new(dir).join("bus")).is_ok_and(|meta| meta.file_type().is_socket())
        })
}

fn wait_for_reload(command: Command, limit: Duration) -> Reload {
    try_wait_for_reload(command, limit).unwrap_or(Reload::Failed)
}

fn try_wait_for_reload(mut command: Command, limit: Duration) -> io::Result<Reload> {
    if limit.is_zero() {
        return Ok(Reload::TimedOut);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let start = Instant::now();
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(Reload::Done),
            Ok(Some(_)) => return Ok(Reload::Failed),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(POLL_INTERVAL),
            Ok(None) => break Reload::TimedOut,
            Err(_) => break Reload::Failed,
        }
    };
    let _ = crate::procsignal::signal_group(child.id() as i32, flea::forkjail::SIGKILL);
    let _ = child.kill();
    let _ = child.wait();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_bus_address_or_runtime_socket_is_required() {
        let dir = TestDir::new("default-bus");
        assert!(!bus_available(None, Some(dir.path().as_os_str())));
        assert!(!bus_available(Some(OsStr::new("")), None));
        assert!(bus_available(
            Some(OsStr::new("unix:path=/run/user/1000/bus")),
            None
        ));
        let file = dir.file("bus", "");
        assert!(!bus_available(None, Some(dir.path().as_os_str())));
        fs::remove_file(&file).expect("remove regular file");
        let _listener = UnixListener::bind(file).expect("session socket");
        assert!(bus_available(None, Some(dir.path().as_os_str())));
        assert!(bus_available(
            Some(OsStr::new("")),
            Some(dir.path().as_os_str())
        ));
    }

    #[test]
    fn a_stalled_busctl_is_killed_and_reaped() {
        let dir = TestDir::new("stalled-default-bus");
        let pid_file = dir.join("pid");
        let mut command = Command::new("sh");
        command.args(["-c", "echo $$ > \"$1\"; exec sleep 30", "sh"]);
        command.arg(&pid_file);
        let start = Instant::now();
        assert_eq!(
            wait_for_reload(command, Duration::from_millis(250)),
            Reload::TimedOut
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        let pid = fs::read_to_string(pid_file).expect("helper wrote its PID");
        assert!(!Path::new("/proc").join(pid.trim()).exists());
    }

    #[test]
    fn dbus_send_fallback_waits_for_reply() {
        let cmd = dbus_send_command();
        let args: Vec<_> = cmd.get_args().collect();
        assert!(args.contains(&OsStr::new("--print-reply")), "{args:?}");
    }

    #[test]
    fn missing_busctl_falls_back_to_dbus_send() {
        let dir = TestDir::new("bus-fallback");
        let marker = dir.join("called");
        let mut fallback = Command::new("sh");
        fallback.args(["-c", "printf ok > \"$1\"", "sh"]);
        fallback.arg(&marker);
        assert_eq!(
            reload_with(
                Command::new("/nonexistent/flea-no-busctl"),
                fallback,
                Duration::from_secs(2)
            ),
            Reload::Done
        );
        assert_eq!(fs::read_to_string(marker).unwrap(), "ok");
    }

    #[test]
    fn expired_deadline_times_out_without_spawning_or_leaking_descendants() {
        let dir = TestDir::new("expired-default-bus");
        let marker = dir.join("spawned");
        let mut command = Command::new("sh");
        command.args(["-c", "printf spawned > \"$1\"", "sh"]);
        command.arg(&marker);
        assert_eq!(wait_for_reload(command, Duration::ZERO), Reload::TimedOut);
        assert!(!marker.exists());

        let child_pid = dir.join("child.pid");
        let mut grouped = Command::new("sh");
        grouped.args(["-c", "sleep 30 >/dev/null 2>&1 & echo $! > \"$1\"; wait", "sh"]);
        grouped.arg(&child_pid);
        assert_eq!(
            wait_for_reload(grouped, Duration::from_millis(250)),
            Reload::TimedOut
        );
        let pid = fs::read_to_string(child_pid).expect("descendant PID recorded");
        let proc_path = Path::new("/proc").join(pid.trim());
        let start = Instant::now();
        while proc_path.exists() && start.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!proc_path.exists(), "descendant survived process-group kill");
    }
}
