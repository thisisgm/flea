use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const SERVICE: &str = "xdg-desktop-portal.service";
const FRONTEND: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const IFACE: &str = "org.freedesktop.portal.FileChooser";
const RESTART_TIMEOUT: Duration = Duration::from_secs(15);
const BUSCTL_TIMEOUT: Duration = Duration::from_secs(5);
const BUSCTL_EXIT_GRACE: Duration = Duration::from_secs(1);
const BUSCTL_KILL_TIMEOUT: Duration = BUSCTL_TIMEOUT.saturating_add(BUSCTL_EXIT_GRACE);
const HELPER_STDOUT_MAX: usize = 64 * 1024;
pub const RESTART_WARNING: &str = "the portal restart could not be verified. Run: systemctl --user restart xdg-desktop-portal; then: journalctl --user -u xdg-desktop-portal.service -b --no-pager";

// A stopped frontend stays stopped, and a live one must export FileChooser before success is reported.
pub fn restart() -> bool {
    systemctl().as_deref().is_some_and(restart_with)
}

pub fn systemctl() -> Option<PathBuf> {
    flea::runtime_program::find(OsStr::new("systemctl"))
}

pub fn restart_with(systemctl: &Path) -> bool {
    restart_with_before(
        systemctl,
        Instant::now() + RESTART_TIMEOUT.saturating_add(BUSCTL_KILL_TIMEOUT),
    )
    .is_ok()
}

pub fn restart_with_before(systemctl: &Path, deadline: Instant) -> Result<(), &'static str> {
    if Instant::now() < deadline {
        let mut restart = Command::new(systemctl);
        restart.args(["--user", "try-restart", SERVICE]);
        let restart_dl = deadline.min(Instant::now() + RESTART_TIMEOUT);
        let restarted = bounded_before(restart, restart_dl).is_some_and(|out| out.status.success());
        if restarted && Instant::now() < deadline {
            let probe_dl = deadline.min(Instant::now() + BUSCTL_KILL_TIMEOUT);
            let secs = probe_dl
                .saturating_duration_since(Instant::now())
                .min(BUSCTL_TIMEOUT)
                .as_secs()
                .max(1);
            let mut probe = Command::new("busctl");
            let probe_timeout = format!("--timeout={secs}s");
            probe.args([
                "--user",
                "--auto-start=no",
                &probe_timeout,
                "get-property",
                FRONTEND,
                OBJECT,
                IFACE,
                "version",
            ]);
            if bounded_before(probe, probe_dl)
                .is_some_and(|out| out.status.success() && ready_reply(&out.stdout))
            {
                return Ok(());
            }
        }
    }
    Err(RESTART_WARNING)
}

// Sample input: b"u 4\n" is the unsigned FileChooser version reported by busctl.
fn ready_reply(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let mut words = text.split_whitespace();
    words.next() == Some("u")
        && words
            .next()
            .and_then(|value| value.parse::<u32>().ok())
            .is_some_and(|version| version > 0)
        && words.next().is_none()
}

// Grouped capture bounds systemctl/busctl even when a descendant keeps stdout open after leader exit.
fn bounded_before(mut command: Command, deadline: Instant) -> Option<Output> {
    if Instant::now() >= deadline {
        return None;
    }
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    crate::child_output::capture_output(child, deadline, [HELPER_STDOUT_MAX, 0]).ok()
}

#[cfg(test)]
fn bounded(command: Command, limit: Duration) -> Option<Output> {
    bounded_before(command, Instant::now() + limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn a_frontend_must_answer_a_nonzero_unsigned_filechooser_version() {
        assert!(ready_reply(b"u 4\n"));
        assert!(ready_reply(b"u 1\n"));
        for refused in [
            b"".as_slice(),
            b"u 0\n",
            b"s 4\n",
            b"u -1\n",
            b"u 4294967296\n",
            b"u 4 trailing",
            b"\xff",
        ] {
            assert!(!ready_reply(refused), "refused: {:?}", refused);
        }
    }

    #[test]
    fn a_stalled_helper_is_killed_and_reaped_at_the_bound() {
        let mut command = Command::new("/bin/sleep");
        command.arg("10");
        let start = Instant::now();
        assert!(bounded(command, Duration::from_millis(50)).is_none());
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn restart_with_before_respects_deadline_and_kills_stdout_descendants() {
        let dir = TestDir::new("chooser-startup-bounded");
        let marker = dir.join("spawned");
        let expired = dir.script("systemctl", &format!("#!/bin/sh\n: > '{}'\n", marker.display()));
        assert_eq!(restart_with_before(&expired, Instant::now()), Err(RESTART_WARNING));
        assert!(!marker.exists());

        let pid_file = dir.join("desc.pid");
        let leaky = dir.script(
            "systemctl-leaky",
            &format!("#!/bin/sh\nsleep 30 & echo $! > '{}'\nexit 0\n", pid_file.display()),
        );
        let start = Instant::now();
        assert_eq!(
            restart_with_before(&leaky, start + Duration::from_millis(200)),
            Err(RESTART_WARNING)
        );
        assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let proc_path = Path::new("/proc").join(pid.trim());
        let wait = Instant::now();
        while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!proc_path.exists(), "descendant holding stdout survived kill");
    }
}
