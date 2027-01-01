use super::super::*;
use super::{wait_for_pid, wait_pid_gone, ProbeChildGuard};
use crate::backend::testdir::TestDir;
use std::fs;
use std::time::Duration;

const PROBE_FALLBACK_CHILD: &str =
    "omarchydock::tests::fallback_tests::isolated_probe_custom_fallbacks";

const STALL_DOCK_SCRIPT: &str = r#"#!/bin/sh
root=${0%/*}
: > "$root/dock-reached"
printf 'folio\nchrome\n'
"#;

const STALLED_SH_SCRIPT: &str = r#"#!/bin/sh
root=${0%/*}
sleep 30 >/dev/null 2>&1 & p=$!
printf '%s\n' "$p" > "$root/fallback.pid.tmp" && mv "$root/fallback.pid.tmp" "$root/fallback.pid"
wait
"#;

const CUSTOM_DOCK_SCRIPT: &str = r#"#!/bin/sh
root=${0%/*}
printf '%s' "${OMARCHY_PATH-UNSET}" > "$root/seen-custom"
printf 'folio\nchrome\n'
"#;

const UNPUBLISHED_PID_SCRIPT: &str = r#"#!/bin/sh
root=${0%/*}
sleep 30 >/dev/null 2>&1 & p=$!
printf '%s\n' "$p" > "$root/actual.pid.tmp" && mv "$root/actual.pid.tmp" "$root/actual.pid"
wait
"#;

fn run_stalled_and_custom_fallback(dir: &TestDir, prefix: &str) {
    let rel = |leaf: &str| {
        if prefix.is_empty() {
            leaf.to_string()
        } else {
            format!("{prefix}/{leaf}")
        }
    };
    let root = if prefix.is_empty() {
        dir.path().to_path_buf()
    } else {
        dir.dir(prefix)
    };
    let user_dir = dir.dir(&rel("home/.local/share/omarchy"));
    let sys_dir = dir.dir(&rel("usr/share/omarchy"));
    dir.file(&rel("file-user"), "not a dir\n");
    dir.script(&rel("custom-dock"), CUSTOM_DOCK_SCRIPT);
    let pid_file = root.join("fallback.pid");
    let reached = root.join("dock-reached");
    let dock = dir.script(&rel("omarchy-dock"), STALL_DOCK_SCRIPT);
    let stalled_shell = dir.script(&rel("stalled-sh"), STALLED_SH_SCRIPT);

    let child = ProbeChildGuard::new(
        spawn_probe_in(&dock, &stalled_shell, false, Some(&user_dir), &sys_dir)
            .expect("stalled fallback discovery should spawn"),
    );
    let pid = wait_for_pid(&pid_file, Duration::from_secs(5)).expect("stalled fallback child PID");
    let started = Instant::now();
    assert!(!child.finish(started + Duration::from_millis(120)));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stalled fallback discovery did not return within the deadline"
    );
    assert!(
        wait_pid_gone(&pid, Duration::from_secs(2)),
        "stalled fallback grandchild was not reaped"
    );
    assert!(
        !reached.exists(),
        "dock helper must not execute when fallback discovery stalls"
    );

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", PROBE_FALLBACK_CHILD, "--nocapture"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("FLEA_PROBE_FALLBACK_ROOT", &root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn stalled_fallback_discovery_is_bounded_and_reaped_and_resolves_custom_paths() {
    let dir = TestDir::new("omarchy-probe-stalled-fallback");
    run_stalled_and_custom_fallback(&dir, "");
}

#[test]
fn apostrophe_sandbox_fallback_discovery_and_stall_fixtures_succeed() {
    let dir = TestDir::new("omarchy-probe-apostrophe");
    run_stalled_and_custom_fallback(&dir, "Casey's temp");
}

#[test]
fn failed_pid_publication_reaps_child_process_group() {
    let dir = TestDir::new("omarchy-probe-unpublished-pid");
    let user_dir = dir.dir("home/.local/share/omarchy");
    let sys_dir = dir.dir("usr/share/omarchy");
    let dock = dir.script("omarchy-dock", STALL_DOCK_SCRIPT);
    let helper = dir.script("unpublished-sh", UNPUBLISHED_PID_SCRIPT);
    let actual_pid_file = dir.join("actual.pid");
    let never_published = dir.join("never-published.pid");

    let (leader_pid, grandchild_pid) = {
        let child = ProbeChildGuard::new(
            spawn_probe_in(&dock, &helper, false, Some(&user_dir), &sys_dir)
                .expect("unpublished probe should spawn"),
        );
        let leader = child.id().to_string();
        let grandchild =
            wait_for_pid(&actual_pid_file, Duration::from_secs(5)).expect("grandchild PID");
        let missing = wait_for_pid(&never_published, Duration::from_millis(80));
        assert!(missing.is_err(), "expected missing PID publication timeout");
        (leader, grandchild)
    };

    assert!(
        wait_pid_gone(&leader_pid, Duration::from_secs(2)),
        "leader pid {leader_pid} was not reaped by ProbeChildGuard"
    );
    assert!(
        wait_pid_gone(&grandchild_pid, Duration::from_secs(2)),
        "grandchild pid {grandchild_pid} survived ProbeChildGuard drop"
    );
    assert!(!dir.join("dock-reached").exists());
}

#[test]
fn isolated_probe_custom_fallbacks() {
    let Some(root_os) = std::env::var_os("FLEA_PROBE_FALLBACK_ROOT") else {
        return;
    };
    let root = PathBuf::from(root_os);
    let user_dir = root.join("home/.local/share/omarchy");
    let sys_dir = root.join("usr/share/omarchy");
    let missing_user = root.join("missing-user");
    let missing_sys = root.join("missing-sys");
    let file_user = root.join("file-user");
    let seen = root.join("seen-custom");
    let helper = root.join("custom-dock");

    for (label, user, sys, expected) in [
        (
            "user-present",
            Some(user_dir.as_path()),
            sys_dir.as_path(),
            user_dir.to_string_lossy().into_owned(),
        ),
        (
            "user-missing",
            Some(missing_user.as_path()),
            sys_dir.as_path(),
            sys_dir.to_string_lossy().into_owned(),
        ),
        (
            "user-file",
            Some(file_user.as_path()),
            sys_dir.as_path(),
            sys_dir.to_string_lossy().into_owned(),
        ),
        (
            "no-home",
            None,
            sys_dir.as_path(),
            sys_dir.to_string_lossy().into_owned(),
        ),
        (
            "both-missing",
            Some(missing_user.as_path()),
            missing_sys.as_path(),
            "UNSET".to_string(),
        ),
    ] {
        let child = ProbeChildGuard::new(
            spawn_probe_in(&helper, Path::new(PROBE_SH), false, user, sys)
                .expect("probe should spawn"),
        );
        assert!(
            child.finish(Instant::now() + Duration::from_secs(5)),
            "{label}"
        );
        assert_eq!(fs::read_to_string(&seen).unwrap(), expected, "{label}");
    }
}
