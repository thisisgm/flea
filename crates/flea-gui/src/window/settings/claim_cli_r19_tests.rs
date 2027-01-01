// Real-CLI Settings completed() regression tests for bounded display, 32 KiB stderr, and Hyprland rollback.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r19_tests::isolated_real_cli_completed_r19";
const RIVAL_MIMEAPPS: &str =
    "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n";
const ORIGINAL_BINDINGS: &str =
    "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'rival' })\n";
const DESKTOP_BODY: &str = "[Desktop Entry]\nType=Application\nName=App\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n";
const DIRS: &str =
    "bin home config/hypr sysconfig data/applications sysdata/applications state run tmp";

struct Sandbox {
    root: PathBuf,
}

impl Sandbox {
    fn new(case: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pid = std::process::id();
        let root = std::env::temp_dir().join(format!("flea-test-claim-r19-{case}-{pid}-{nonce}"));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "claim cli r19 test\n").unwrap();
        let flea = root.join("data/applications/com.thisisgm.flea.desktop");
        let rival = root.join("sysdata/applications/rival.desktop");
        fs::write(flea, DESKTOP_BODY).unwrap();
        fs::write(rival, DESKTOP_BODY).unwrap();
        fs::write(root.join("config/hypr/bindings.lua"), ORIGINAL_BINDINGS).unwrap();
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
        for name in ["sleeper.pids", "hyprctl.pids"] {
            if let Ok(raw) = fs::read_to_string(self.root.join(name)) {
                for pid in raw.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
                    let _ = flea::procsignal::signal_group(pid, flea::forkjail::SIGKILL);
                    let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
                }
            }
        }
        if self.root.is_absolute()
            && self.root.join(".flea-test-sandbox").is_file()
            && self
                .root
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("flea-test-claim-r19-"))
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

fn oversized_token() -> String {
    let suffix = ".desktop";
    format!("{}{suffix}", "a".repeat(40_960 - suffix.len()))
}

fn assert_no_leaked_stage(case: &str, tmp_dir: &Path) {
    let leaked: Vec<String> = fs::read_dir(tmp_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name.starts_with("flea-mime-stage-"))
        .collect();
    assert!(leaked.is_empty(), "{case}: leaked staging dirs: {leaked:?}");
}

fn assert_rival_0600(mimeapps: &Path) {
    assert_eq!(fs::read_to_string(mimeapps).unwrap(), RIVAL_MIMEAPPS);
    let mode = fs::metadata(mimeapps).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

fn assert_pids_dead(pid_file: &Path, expected_min: usize) {
    let pids: Vec<i32> = fs::read_to_string(pid_file)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse::<i32>().ok())
        .collect();
    assert!(pids.len() >= expected_min, "got {pids:?}");
    for pid in pids {
        let proc_path = Path::new("/proc").join(pid.to_string());
        let wait = Instant::now();
        while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!proc_path.exists(), "PID {pid} stayed alive");
    }
}

fn configure_case(sb: &Sandbox, case: &str) {
    let mimeapps = sb.path("config/mimeapps.list");
    match case {
        "oversized_stdout_success" => {
            let token = oversized_token();
            let cache = format!(
                "[MIME Cache]\ninode/directory={token};\nx-scheme-handler/trash={token};\n"
            );
            fs::write(sb.path("data/applications/mimeinfo.cache"), cache).unwrap();
            write_script(
                &sb.path("bin/systemctl"),
                "printf '%s\\n' \"$*\" >> \"$CLAIM_CLI_ROOT/systemctl.args\"\nexit 0",
            );
            write_script(&sb.path("bin/busctl"), "printf 'u 4\\n'\nexit 0");
        }
        "oversized_stdout_mismatch_rollback" => {
            write_mimeapps_0600(&mimeapps, RIVAL_MIMEAPPS);
            fs::write(sb.path("token40k.txt"), format!("{}\n", oversized_token())).unwrap();
            fs::write(sb.path("diag40k.txt"), vec![b'D'; 40 * 1024]).unwrap();
            write_script(
                &sb.path("bin/xdg-mime"),
                r#"if [ "$1" = query ] && [ "$2" = default ] && [ -p /dev/stderr ] \
   && grep -q 'com.thisisgm.flea.desktop' "$XDG_CONFIG_HOME/mimeapps.list" 2>/dev/null; then
    cat "$CLAIM_CLI_ROOT/diag40k.txt" >&2
    if [ "$3" = x-scheme-handler/trash ]; then
        cat "$CLAIM_CLI_ROOT/token40k.txt"
        exit 0
    fi
fi
exec "$CLAIM_CLI_REAL_XDG" "$@""#,
            );
        }
        "slow_hyprctl_after_delayed_setter" => {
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
            write_script(
                &sb.path("bin/hyprctl"),
                r#"case "$1" in
    configerrors)
        count=$(cat "$CLAIM_CLI_ROOT/hypr.count" 2>/dev/null || echo 0)
        count=$((count + 1))
        printf '%s\n' "$count" > "$CLAIM_CLI_ROOT/hypr.count"
        [ "$count" -eq 1 ] && exit 0
        printf '%s\n' "$$" >> "$CLAIM_CLI_ROOT/hyprctl.pids"
        sleep 8 >/dev/null 2>&1 &
        spid="$!"
        printf '%s\n' "$spid" >> "$CLAIM_CLI_ROOT/sleeper.pids"
        wait "$spid"
        printf 'syntax error in bindings.lua\n'
        exit 0 ;;
    binds|reload) exit 0 ;;
esac
exit 1"#,
            );
        }
        other => panic!("unknown case: {other}"),
    }
}

fn run_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let real_xdg = find_real_xdg_mime();
    let sb = Sandbox::new(case);
    configure_case(&sb, case);
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let path_env = format!("{}:{inherited}", sb.path("bin").display());
    let bus_env = format!("unix:path={}/no-bus", sb.path("run").display());
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", CHILD, "--nocapture"])
        .env_clear()
        .envs([
            ("PATH", path_env),
            ("DBUS_SESSION_BUS_ADDRESS", bus_env),
            ("XDG_CURRENT_DESKTOP", "Test".to_string()),
            ("LC_ALL", "C.UTF-8".to_string()),
            ("CLAIM_CLI_CASE", case.to_string()),
        ])
        .envs([
            ("HOME", sb.path("home")),
            ("TMPDIR", sb.path("tmp")),
            ("XDG_CONFIG_HOME", sb.path("config")),
            ("XDG_CONFIG_DIRS", sb.path("sysconfig")),
            ("XDG_DATA_HOME", sb.path("data")),
            ("XDG_DATA_DIRS", sb.path("sysdata")),
            ("XDG_STATE_HOME", sb.path("state")),
            ("XDG_RUNTIME_DIR", sb.path("run")),
            ("OMARCHY_PATH", sb.path("missing")),
            ("CLAIM_CLI_ROOT", sb.root.clone()),
            ("CLAIM_CLI_FLEA_BIN", flea_bin),
            ("CLAIM_CLI_REAL_XDG", real_xdg),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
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
fn isolated_real_cli_completed_r19() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let mimeapps = root.join("config/mimeapps.list");
    let bindings = root.join("config/hypr/bindings.lua");
    let tmp_dir = root.join("tmp");
    let mut claim = Claim {
        handler: "rival.desktop".into(),
        trash_handler: "rival.desktop".into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert_eq!(claim.start(), Some(true));
    let started = Instant::now();
    let claim = completed(claim, flea_bin);
    let elapsed = started.elapsed();
    assert!(!claim.running, "{case}: claim.running must clear");

    match case.as_str() {
        "oversized_stdout_success" => {
            assert!(
                !matches!(claim.note, Some((_, Role::Error))),
                "expected success without error, got {:?}",
                claim.note
            );
            assert_eq!(claim.handler, DESKTOP);
            assert_eq!(claim.trash_handler, DESKTOP);
            let args = fs::read_to_string(root.join("systemctl.args")).unwrap_or_default();
            assert!(args.contains("xdg-desktop-portal.service"), "{args:?}");
            assert_no_leaked_stage(&case, &tmp_dir);
        }
        "oversized_stdout_mismatch_rollback" => {
            let note = match &claim.note {
                Some((Text::Data(msg), Role::Error)) => msg.clone(),
                other => panic!("{case}: expected Role::Error note, got {other:?}"),
            };
            assert_ne!(note, "flea --default output could not be read");
            assert!(note.contains("x-scheme-handler/trash"), "{note}");
            assert!(note.contains("still resolves to"), "{note}");
            assert_rival_0600(&mimeapps);
            assert_eq!(claim.handler, "rival.desktop");
            assert_eq!(claim.trash_handler, "rival.desktop");
            assert_no_leaked_stage(&case, &tmp_dir);
        }
        "slow_hyprctl_after_delayed_setter" => {
            let note = match &claim.note {
                Some((Text::Data(msg), Role::Error)) => msg.clone(),
                other => panic!("{case}: expected Role::Error note, got {other:?}"),
            };
            assert!(elapsed < Duration::from_secs(14), "{elapsed:?}; {note:?}");
            assert_ne!(note, "flea --default timed out");
            assert!(note.contains("xdg-mime"), "{note}");
            assert!(note.contains("timed out"), "{note}");
            let bindings_text = fs::read_to_string(&bindings).unwrap();
            assert_eq!(bindings_text, ORIGINAL_BINDINGS);
            assert!(!bindings_text.contains("flea --default"));
            assert_rival_0600(&mimeapps);
            assert_pids_dead(&root.join("hyprctl.pids"), 1);
            assert_pids_dead(&root.join("sleeper.pids"), 3);
            assert_no_leaked_stage(&case, &tmp_dir);
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn oversized_resolver_stdout_succeeds_and_restarts_portal() {
    run_case("oversized_stdout_success");
}

#[test]
fn oversized_resolver_stdout_and_stderr_preserve_rollback_refusal() {
    run_case("oversized_stdout_mismatch_rollback");
}

#[test]
fn slow_post_write_hyprctl_rolls_back_bindings_within_budget() {
    run_case("slow_hyprctl_after_delayed_setter");
}
