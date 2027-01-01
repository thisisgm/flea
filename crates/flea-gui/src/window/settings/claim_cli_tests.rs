// Real-CLI Settings completed() regression tests for coordinated resolver budget and stderr caps.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_tests::isolated_real_cli_completed";
const RIVAL_MIMEAPPS: &str =
    "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n";
const FLEA_MIMEAPPS: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";
const DIRS: [&str; 9] = [
    "bin",
    "home",
    "config/hypr",
    "sysconfig",
    "data/applications",
    "sysdata/applications",
    "state",
    "run",
    "tmp",
];

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(case: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-cli-{case}-{}-{nonce}",
            std::process::id()
        ));
        for dir in DIRS {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "claim cli test\n").unwrap();
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nType=Application\nName=Flea\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        )
        .unwrap();
        fs::write(
            root.join("sysdata/applications/rival.desktop"),
            "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        )
        .unwrap();
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'rival' })\n",
        )
        .unwrap();
        for stub in ["hyprctl", "systemctl", "busctl"] {
            write_script(&root.join("bin").join(stub), "exit 1");
        }
        Self { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(self.root.join("sleeper.pids")) {
            for pid in raw.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
                let _ = flea::procsignal::signal_group(pid, flea::forkjail::SIGKILL);
                let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
            }
        }
        if self.root.is_absolute()
            && self.root.join(".flea-test-sandbox").is_file()
            && self
                .root
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("flea-test-claim-cli-"))
        {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn write_script(path: &Path, body: &str) {
    let text = format!("#!/bin/sh\n{body}\n");
    flea::executable_file::write(path, text.as_bytes(), 0o700).unwrap();
}

fn find_real_xdg_mime() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join("xdg-mime"))
        .find(|p| p.is_file())
        .expect("real xdg-mime must be installed")
}

fn write_mimeapps_0600(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn assert_rival_restored(case: &str, mimeapps: &Path, tmp_dir: &Path, claim: &Claim) {
    assert_eq!(
        fs::read_to_string(mimeapps).unwrap(),
        RIVAL_MIMEAPPS,
        "{case}: mimeapps.list was not restored"
    );
    assert_eq!(
        fs::metadata(mimeapps).unwrap().permissions().mode() & 0o777,
        0o600,
        "{case}: mode was not preserved"
    );
    let leaked: Vec<String> = fs::read_dir(tmp_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.starts_with("flea-mime-stage-"))
        .collect();
    assert!(leaked.is_empty(), "{case}: leaked staging dirs: {leaked:?}");
    assert_eq!(claim.handler, "rival.desktop");
    assert_eq!(claim.trash_handler, "rival.desktop");
}

fn assert_pids_dead(pid_file: &Path, expected_min: usize, expected_max: Option<usize>) {
    let raw = fs::read_to_string(pid_file).unwrap_or_default();
    let pids: Vec<i32> = raw
        .lines()
        .filter_map(|l| l.trim().parse::<i32>().ok())
        .collect();
    assert!(
        pids.len() >= expected_min,
        "expected >= {expected_min} helper PIDs, got {pids:?}"
    );
    if let Some(max) = expected_max {
        assert!(
            pids.len() <= max,
            "expected <= {max} helper PIDs, got {pids:?}"
        );
    }
    for pid in pids {
        let proc_path = Path::new("/proc").join(pid.to_string());
        let wait = Instant::now();
        while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !proc_path.exists(),
            "helper PID {pid} stayed alive after completed()"
        );
    }
}

fn configure_case(sb: &Sandbox, case: &str) {
    let mimeapps = sb.path("config/mimeapps.list");
    let test_override = "[Default Applications]\nx-scheme-handler/trash=rival.desktop\n";
    match case {
        "delayed_post_publish_rollback" => {
            write_mimeapps_0600(&mimeapps, RIVAL_MIMEAPPS);
            fs::write(sb.path("config/test-mimeapps.list"), test_override).unwrap();
            write_script(
                &sb.path("bin/xdg-mime"),
                r#"if [ "$1" = query ] && [ "$2" = default ] && [ -p /dev/stderr ] \
   && grep -q 'com.thisisgm.flea.desktop' "$XDG_CONFIG_HOME/mimeapps.list" 2>/dev/null; then
    sleep 8 >/dev/null 2>&1 &
    spid="$!"
    printf '%s\n%s\n' "$$" "$spid" >> "$CLAIM_CLI_ROOT/sleeper.pids"
    wait "$spid"
fi
exec "$CLAIM_CLI_REAL_XDG" "$@""#,
            );
        }
        "delayed_setter_stage_cleanup" => {
            write_mimeapps_0600(&mimeapps, RIVAL_MIMEAPPS);
            write_script(
                &sb.path("bin/xdg-mime"),
                r#"if [ "$1" = default ] && [ "$3" = inode/directory ]; then
    sleep 7 >/dev/null 2>&1 &
    spid="$!"
    printf '%s\n%s\n' "$$" "$spid" >> "$CLAIM_CLI_ROOT/sleeper.pids"
    wait "$spid"
    exec "$CLAIM_CLI_REAL_XDG" "$@"
fi
if [ "$1" = default ] && [ "$3" = x-scheme-handler/trash ]; then
    printf '%s\n' "$$" >> "$CLAIM_CLI_ROOT/sleeper.pids"
    exec sleep 20
fi
exec "$CLAIM_CLI_REAL_XDG" "$@""#,
            );
        }
        "release_both_stderr_sleepers" => {
            write_mimeapps_0600(&mimeapps, FLEA_MIMEAPPS);
            write_script(
                &sb.path("bin/xdg-mime"),
                r#"if [ "$1" = query ] && [ "$2" = default ] && [ -p /dev/stderr ]; then
    sleep 60 >/dev/null &
    printf '%s\n' "$!" >> "$CLAIM_CLI_ROOT/sleeper.pids"
fi
exec "$CLAIM_CLI_REAL_XDG" "$@""#,
            );
        }
        "cumulative_stderr_rollback" => {
            write_mimeapps_0600(&mimeapps, RIVAL_MIMEAPPS);
            fs::write(sb.path("config/test-mimeapps.list"), test_override).unwrap();
            let mut payload = vec![b'D'; 40 * 1024];
            // Place a 3-byte UTF-8 sequence across the 32 KiB boundary without a trailing newline.
            payload[32 * 1024 - 2] = 0xE2;
            payload[32 * 1024 - 1] = 0x82;
            payload[32 * 1024] = 0xAC;
            fs::write(sb.path("diag40k.txt"), &payload).unwrap();
            write_script(
                &sb.path("bin/xdg-mime"),
                r#"if [ "$1" = query ] && [ "$2" = default ] && [ -p /dev/stderr ] \
   && grep -q 'com.thisisgm.flea.desktop' "$XDG_CONFIG_HOME/mimeapps.list" 2>/dev/null; then
    printf '%s\n' "$3" >> "$CLAIM_CLI_ROOT/diag.calls"
    cat "$CLAIM_CLI_ROOT/diag40k.txt" >&2
fi
exec "$CLAIM_CLI_REAL_XDG" "$@""#,
            );
        }
        other => panic!("unknown case: {other}"),
    }
}

fn run_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(
        flea_bin.is_file(),
        "build the matching flea binary before this test: {}",
        flea_bin.display()
    );
    let real_xdg = find_real_xdg_mime();
    let sb = Sandbox::new(case);
    configure_case(&sb, case);
    let inherited_path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture"])
        .env_clear()
        .env(
            "PATH",
            format!("{}:{inherited_path}", sb.path("bin").display()),
        )
        .env("HOME", sb.path("home"))
        .env("TMPDIR", sb.path("tmp"))
        .env("XDG_CONFIG_HOME", sb.path("config"))
        .env("XDG_CONFIG_DIRS", sb.path("sysconfig"))
        .env("XDG_DATA_HOME", sb.path("data"))
        .env("XDG_DATA_DIRS", sb.path("sysdata"))
        .env("XDG_STATE_HOME", sb.path("state"))
        .env("XDG_RUNTIME_DIR", sb.path("run"))
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/no-bus", sb.path("run").display()),
        )
        .env("XDG_CURRENT_DESKTOP", "Test")
        .env("OMARCHY_PATH", sb.path("missing"))
        .env("LC_ALL", "C")
        .env("CLAIM_CLI_CASE", case)
        .env("CLAIM_CLI_ROOT", &sb.root)
        .env("CLAIM_CLI_FLEA_BIN", &flea_bin)
        .env("CLAIM_CLI_REAL_XDG", &real_xdg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{case}: completed() exceeded 25 s watchdog");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{case} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "{case} did not run child:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn isolated_real_cli_completed() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let mimeapps = root.join("config/mimeapps.list");
    let tmp_dir = root.join("tmp");
    let pid_file = root.join("sleeper.pids");
    let release = case == "release_both_stderr_sleepers";
    let mut claim = Claim {
        handler: if release { DESKTOP } else { "rival.desktop" }.into(),
        trash_handler: if release { DESKTOP } else { "rival.desktop" }.into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert_eq!(claim.start(), Some(!release));
    let started = Instant::now();
    let claim = completed(claim, flea_bin);
    let elapsed = started.elapsed();
    assert!(!claim.running, "{case}: claim.running must clear");
    let note = match &claim.note {
        Some((Text::Data(msg), Role::Error)) => msg.clone(),
        other => panic!("{case}: expected Role::Error Text::Data note, got {other:?}"),
    };

    match case.as_str() {
        "delayed_post_publish_rollback" | "delayed_setter_stage_cleanup" => {
            assert!(
                elapsed < Duration::from_secs(14),
                "{case}: finished too late ({elapsed:?}); note={note:?}"
            );
            assert_rival_restored(&case, &mimeapps, &tmp_dir, &claim);
            assert_pids_dead(&pid_file, 2, None);
            assert_ne!(note, "flea --default timed out");
            assert!(
                note.contains("xdg-mime") && note.contains("timed out"),
                "{note}"
            );
        }
        "release_both_stderr_sleepers" => {
            assert!(
                elapsed < Duration::from_secs(14),
                "{case}: finished too late ({elapsed:?}); note={note:?}"
            );
            assert_pids_dead(&pid_file, 1, Some(1));
            assert_ne!(note, "flea --default off timed out");
            assert!(
                note.contains("xdg-mime") && note.contains("timed out"),
                "{note}"
            );
        }
        "cumulative_stderr_rollback" => {
            assert_ne!(note, "flea --default output could not be read");
            assert_eq!(
                fs::read_to_string(root.join("diag.calls")).unwrap_or_default(),
                "inode/directory\nx-scheme-handler/trash\n"
            );
            assert_rival_restored(&case, &mimeapps, &tmp_dir, &claim);
            assert!(
                note.contains("x-scheme-handler/trash")
                    && note.contains("rival.desktop")
                    && note.contains("test-mimeapps.list"),
                "expected trash mismatch refusal at column 1, got: {note}"
            );
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn delayed_post_publish_mismatch_rolls_back_before_settings_timeout() {
    run_case("delayed_post_publish_rollback");
}

#[test]
fn delayed_setter_cleans_stage_and_reaps_helper_before_settings_timeout() {
    run_case("delayed_setter_stage_cleanup");
}

#[test]
fn release_with_both_queries_holding_stderr_sleepers_finishes_within_budget() {
    run_case("release_both_stderr_sleepers");
}

#[test]
fn cumulative_stderr_diagnostics_preserve_rollback_and_flea_refusal() {
    run_case("cumulative_stderr_rollback");
}
