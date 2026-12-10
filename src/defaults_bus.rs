use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::FileTypeExt;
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

pub(super) fn reload_note(mut line: String) -> String {
    match reload_session_bus() {
        Reload::Unavailable | Reload::Done => return line,
        Reload::Failed => line.push_str(". Session bus reload failed."),
        Reload::TimedOut => line.push_str(". Session bus reload timed out."),
    }
    line.push_str(" Run busctl --user call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig or log out and back in.");
    line
}

// The broker can cache file registrations until ReloadConfig.
fn reload_session_bus() -> Reload {
    let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    if !bus_available(address.as_deref(), runtime.as_deref()) {
        return Reload::Unavailable;
    }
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
    wait_for_reload(command, WAIT_LIMIT)
}

fn bus_available(address: Option<&OsStr>, runtime: Option<&OsStr>) -> bool {
    address.is_some_and(|value| !value.is_empty())
        || runtime.filter(|dir| !dir.is_empty()).is_some_and(|dir| {
            fs::metadata(Path::new(dir).join("bus")).is_ok_and(|meta| meta.file_type().is_socket())
        })
}

fn wait_for_reload(mut command: Command, limit: Duration) -> Reload {
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return Reload::Failed;
    };
    let start = Instant::now();
    let result = loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Reload::Done,
            Ok(Some(_)) => return Reload::Failed,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(POLL_INTERVAL),
            Ok(None) => break Reload::TimedOut,
            Err(_) => break Reload::Failed,
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result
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
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "echo $$ > \"$1\"; exec /bin/sleep 30", "sh"]);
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
}
