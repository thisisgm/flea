use super::*;
use crate::backend::testdir::TestDir;
use std::fs;
use std::time::Duration;

#[path = "omarchydock_probe_fallback_tests.rs"]
mod fallback_tests;

const PROBE_ENV_CHILD: &str = "omarchydock::tests::isolated_probe_omarchy_path";
const PROBE_SPAWN_CHILD: &str = "omarchydock::tests::isolated_probe_spawn_mode";

const SLOW_PROBE_SCRIPT: &str = r#"#!/bin/sh
root=${0%/*}
sleep 30 >/dev/null 2>&1 & p=$!
printf '%s\n' "$p" > "$root/slow.pid.tmp" && mv "$root/slow.pid.tmp" "$root/slow.pid"
wait
"#;

const SET_U_DOCK_SCRIPT: &str = r#"#!/bin/sh
set -eu
root=${0%/*}
printf '%s' "$OMARCHY_PATH" > "$root/seen-omarchy-path"
printf 'folio\nchrome\n'
"#;

pub(super) struct ProbeChildGuard(Option<std::process::Child>);

impl ProbeChildGuard {
    pub(super) fn new(child: std::process::Child) -> Self {
        Self(Some(child))
    }

    pub(super) fn id(&self) -> u32 {
        self.0.as_ref().expect("probe child held").id()
    }

    pub(super) fn finish(mut self, deadline: Instant) -> bool {
        finish_probe(self.0.take().expect("probe child held"), deadline)
    }
}

impl Drop for ProbeChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = crate::procsignal::signal_group(child.id() as i32, crate::forkjail::SIGKILL);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub(super) fn wait_for_pid(pid_file: &Path, timeout: Duration) -> Result<String, String> {
    let started = Instant::now();
    while !pid_file.exists() {
        if started.elapsed() >= timeout {
            return Err(format!("{} was never published", pid_file.display()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::read_to_string(pid_file)
        .map(|text| text.trim().to_owned())
        .map_err(|e| format!("could not read {}: {e}", pid_file.display()))
}

pub(super) fn wait_pid_gone(pid: &str, timeout: Duration) -> bool {
    let proc_path = Path::new("/proc").join(pid.trim());
    let started = Instant::now();
    while proc_path.exists() && started.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(10));
    }
    !proc_path.exists()
}

#[test]
fn resolve_omarchy_path_prefers_first_existing_dir_and_preserves_explicit_env() {
    let dir = TestDir::new("omarchy-path-resolve");
    let missing_user = dir.join("missing-user");
    let file_user = dir.file("file-user", "not a dir\n");
    let user_dir = dir.dir("home/.local/share/omarchy");
    let sys_dir = dir.dir("usr/share/omarchy");

    assert_eq!(
        resolve_omarchy_path_in(None, [user_dir.as_path(), sys_dir.as_path()]),
        Some(user_dir.clone())
    );
    assert_eq!(
        resolve_omarchy_path_in(
            Some(OsStr::new("")),
            [user_dir.as_path(), sys_dir.as_path()]
        ),
        Some(user_dir.clone())
    );
    assert_eq!(
        resolve_omarchy_path_in(None, [missing_user.as_path(), sys_dir.as_path()]),
        Some(sys_dir.clone())
    );
    assert_eq!(
        resolve_omarchy_path_in(None, [file_user.as_path(), sys_dir.as_path()]),
        Some(sys_dir)
    );
    assert_eq!(
        resolve_omarchy_path_in(None, [missing_user.as_path(), file_user.as_path()]),
        None
    );
    assert_eq!(
        resolve_omarchy_path_in(Some(OsStr::new("/custom/omarchy")), [user_dir.as_path()]),
        None
    );
}

#[test]
fn has_unclaimed_default_pin_reports_state_and_handles_missing_error_and_timeout() {
    let dir = TestDir::new("omarchy-dock-probe");
    let deadline = || Instant::now() + Duration::from_secs(5);

    let folio_only = dir.script("folio-only", "#!/bin/sh\nprintf 'folio\\nchrome\\n'\n");
    assert!(has_unclaimed_default_pin_with(&folio_only, deadline()));

    let co_pinned = dir.script(
        "co-pinned",
        "#!/bin/sh\nprintf 'folio\\nchrome\\ncom.thisisgm.flea\\n'\n",
    );
    assert!(has_unclaimed_default_pin_with(&co_pinned, deadline()));

    let nautilus_desktop = dir.script(
        "nautilus",
        "#!/bin/sh\nprintf 'chrome\\norg.gnome.Nautilus.desktop\\n'\n",
    );
    assert!(has_unclaimed_default_pin_with(
        &nautilus_desktop,
        deadline()
    ));

    let flea_only = dir.script(
        "flea-only",
        "#!/bin/sh\nprintf 'com.thisisgm.flea\\nchrome\\n'\n",
    );
    assert!(!has_unclaimed_default_pin_with(&flea_only, deadline()));

    let absent = dir.join("missing-omarchy-dock");
    assert!(!has_unclaimed_default_pin_with(&absent, deadline()));

    let failing = dir.script("failing", "#!/bin/sh\nprintf 'boom\\n' >&2\nexit 1\n");
    assert!(!has_unclaimed_default_pin_with(&failing, deadline()));

    assert!(!has_unclaimed_default_pin_with(&folio_only, Instant::now()));

    let pid_file = dir.join("slow.pid");
    let slow = dir.script("slow", SLOW_PROBE_SCRIPT);
    let child = ProbeChildGuard::new(spawn_probe(&slow).expect("slow probe should spawn"));
    let pid = wait_for_pid(&pid_file, Duration::from_secs(5)).expect("slow probe child PID");
    let started = Instant::now();
    assert!(!child.finish(started + Duration::from_millis(150)));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "timed-out probe did not return promptly"
    );
    assert!(
        wait_pid_gone(&pid, Duration::from_secs(2)),
        "timed-out probe child was not reaped"
    );
}

#[test]
fn probe_supplies_omarchy_path_fallback_for_set_u_dock_helper() {
    for mode in ["unset", "empty", "explicit"] {
        let dir = TestDir::new(&format!("omarchy-probe-{mode}"));
        let user_omarchy = dir.dir("home/.local/share/omarchy");
        let explicit_omarchy = dir.dir("custom-omarchy");
        let seen_file = dir.join("seen-omarchy-path");
        let helper = dir.script("omarchy-dock", SET_U_DOCK_SCRIPT);
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", PROBE_ENV_CHILD, "--nocapture"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.join("home"))
            .env("FLEA_PROBE_TEST_HELPER", &helper)
            .env("FLEA_PROBE_TEST_MODE", mode);
        if mode == "empty" {
            child.env("OMARCHY_PATH", "");
        } else if mode == "explicit" {
            child.env("OMARCHY_PATH", &explicit_omarchy);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = if mode == "explicit" {
            explicit_omarchy
        } else {
            user_omarchy
        };
        assert_eq!(
            fs::read_to_string(&seen_file).unwrap(),
            expected.to_string_lossy()
        );
    }
}

#[test]
fn isolated_probe_omarchy_path() {
    let Some(helper) = std::env::var_os("FLEA_PROBE_TEST_HELPER") else {
        return;
    };
    let mode = std::env::var("FLEA_PROBE_TEST_MODE").unwrap();
    assert!(
        has_unclaimed_default_pin_with(Path::new(&helper), Instant::now() + Duration::from_secs(5)),
        "{mode}: expected unclaimed folio pin to be detected"
    );
}

#[test]
fn probe_delegates_fallback_discovery_to_child_only_when_omarchy_path_unset_or_empty() {
    for mode in ["unset", "empty", "explicit"] {
        let dir = TestDir::new(&format!("omarchy-probe-spawn-{mode}"));
        let missing = dir.join("missing-omarchy-dock");
        let explicit_omarchy = dir.dir("custom-omarchy");
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", PROBE_SPAWN_CHILD, "--nocapture"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.join("home"))
            .env("FLEA_PROBE_MISSING_BIN", &missing)
            .env("FLEA_PROBE_SPAWN_MODE", mode);
        if mode == "empty" {
            child.env("OMARCHY_PATH", "");
        } else if mode == "explicit" {
            child.env("OMARCHY_PATH", &explicit_omarchy);
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{mode}: {}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn isolated_probe_spawn_mode() {
    let Some(missing) = std::env::var_os("FLEA_PROBE_MISSING_BIN") else {
        return;
    };
    let mode = std::env::var("FLEA_PROBE_SPAWN_MODE").unwrap();
    let program = Path::new(&missing);
    if mode == "explicit" {
        assert!(
            spawn_probe(program).is_none(),
            "explicit OMARCHY_PATH must invoke dock directly without a wrapper shell"
        );
    } else {
        let child = ProbeChildGuard::new(spawn_probe(program).expect(
            "unset or empty OMARCHY_PATH must run fallback discovery inside a bounded child",
        ));
        assert!(!child.finish(Instant::now() + Duration::from_secs(5)));
    }
}
