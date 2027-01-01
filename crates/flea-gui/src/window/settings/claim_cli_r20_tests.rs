// Real-CLI Settings completed() tests for R20 rollback, 12 s deadline, and bounded output.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r20_tests::isolated_real_cli_completed_r20";
const RIVAL_MIMEAPPS: &str =
    "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n";
const FLEA_MIMEAPPS: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;rival.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;rival.desktop;\n";
const ORIGINAL_BINDINGS: &str =
    "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'rival' })\n";
const USER_EDIT_BINDINGS: &str =
    "-- user concurrent save\no.bind(\"SUPER + K\", \"Notes\", { launch = 'notes' })\n";
const BOTH_BLOCKS: &str = concat!(
    "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'rival' })\n\n",
    "-- flea --default: begin. Written by `flea --default`; `flea --default off` removes the block whole.\n",
    "do\nend\n-- flea --default: end.\n\n",
    "-- flea --picker: begin. Written by `flea --picker`; `flea --picker off` removes the block whole.\n",
    "o.window(\"com.thisisgm.flea.picker\", { tag = \"+floating-window\" })\n-- flea --picker: end.\n",
);
const DESKTOP_BODY: &str = "[Desktop Entry]\nType=Application\nName=App\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n";
const PORTAL_PATH: &str = "data/xdg-desktop-portal/portals/flea.portal";
const PORTAL_BODY: &str = "[portal]\nDBusName=org.freedesktop.impl.portal.desktop.flea\nInterfaces=org.freedesktop.impl.portal.FileChooser;\n";
const DIRS: &str = "bin home config/hypr config/xdg-desktop-portal sysconfig data/applications data/xdg-desktop-portal/portals sysdata/applications state run tmp";

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r20-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r20 test\n");
        sb.put("data/applications/com.thisisgm.flea.desktop", DESKTOP_BODY);
        sb.put("sysdata/applications/rival.desktop", DESKTOP_BODY);
        write_0600(&sb.path("config/hypr/bindings.lua"), ORIGINAL_BINDINGS);
        for stub in ["hyprctl", "systemctl", "busctl"] {
            sb.script(stub, "exit 1");
        }
        sb
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    fn put(&self, rel: &str, body: impl AsRef<[u8]>) {
        fs::write(self.path(rel), body).unwrap();
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.0.join("bin").join(name);
        let text = format!("#!/bin/sh\n{body}\n");
        flea::executable_file::write(&path, text.as_bytes(), 0o700).unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for name in ["hyprctl.pids", "icons.pids"] {
            if let Ok(raw) = fs::read_to_string(self.0.join(name)) {
                for pid in raw.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
                    let _ = flea::procsignal::signal_group(pid, flea::forkjail::SIGKILL);
                    let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
                }
            }
        }
        if self.0.is_absolute()
            && self.0.join(".flea-test-sandbox").is_file()
            && self
                .0
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("flea-test-claim-r20-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn write_0600(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn assert_file_0600(path: &Path, expected: &str) {
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
    let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

fn find_real_xdg_mime() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join("xdg-mime"))
        .find(|p| p.is_file())
        .expect("real xdg-mime must be installed")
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
    let body = if case == "packaged_picker_off_deadline" {
        FLEA_MIMEAPPS
    } else {
        RIVAL_MIMEAPPS
    };
    write_0600(&sb.path("config/mimeapps.list"), body);
    match case {
        "concurrent_bindings_edit" | "unchanged_bindings_rollback" => {
            sb.put("user-edit.lua", USER_EDIT_BINDINGS);
            let swap = if case == "concurrent_bindings_edit" {
                "cp \"$CLAIM_CLI_ROOT/user-edit.lua\" \"$XDG_CONFIG_HOME/hypr/bindings.lua.u\"\nmv \"$XDG_CONFIG_HOME/hypr/bindings.lua.u\" \"$XDG_CONFIG_HOME/hypr/bindings.lua\"\n"
            } else {
                ""
            };
            let script = format!("case \"$1\" in\nconfigerrors)\n c=$(cat \"$CLAIM_CLI_ROOT/h.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/h.n\"\n [ \"$c\" -eq 1 ] && exit 0\n {swap}exit 1 ;;\nbinds|reload) exit 0 ;;\nesac\nexit 1");
            sb.script("hyprctl", &script);
        }
        "packaged_picker_claim_deadline" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            sb.script(
                "hyprctl",
                "case \"$1\" in\nbinds) sleep 8; exit 0 ;;\nreload) exit 0 ;;\nconfigerrors)\n c=$(cat \"$CLAIM_CLI_ROOT/h.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/h.n\"\n [ \"$c\" -lt 4 ] && exit 0\n printf '%s\\n' \"$$\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"\n sleep 8 >/dev/null 2>&1 & sp=$!; printf '%s\\n' \"$sp\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"; wait \"$sp\"\n printf 'picker syntax error\\n'; exit 0 ;;\nesac\nexit 1",
            );
        }
        "packaged_picker_off_deadline" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            sb.put(
                "config/xdg-desktop-portal/portals.conf",
                "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n",
            );
            write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
            sb.script("systemctl", "exit 0");
            sb.script(
                "hyprctl",
                "[ \"$1\" = reload ] || exit 1\nc=$(cat \"$CLAIM_CLI_ROOT/r.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/r.n\"\n[ \"$c\" -eq 1 ] && { sleep 8; exit 0; }\nprintf '%s\\n' \"$$\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"\nsleep 8 >/dev/null 2>&1 & sp=$!; printf '%s\\n' \"$sp\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"; wait \"$sp\"; exit 0",
            );
        }
        "slow_omarchy_icons_redraw" => {
            fs::create_dir_all(sb.path("omarchy/icons/papercraft")).unwrap();
            sb.script(
                "omarchy-theme-set-icons",
                "printf '%s\\n' \"$$\" >> \"$CLAIM_CLI_ROOT/icons.pids\"\nsleep 16 >/dev/null 2>&1 & sp=$!; printf '%s\\n' \"$sp\" >> \"$CLAIM_CLI_ROOT/icons.pids\"; wait \"$sp\"; exit 27",
            );
        }
        "oversized_binds_and_route" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            let route = format!(
                "[preferred]\norg.freedesktop.impl.portal.FileChooser={};gtk\n",
                "r".repeat(40_960)
            );
            sb.put("config/xdg-desktop-portal/portals.conf", route);
            let binds = format!(
                "bindd\n\tmodmask: 65\n\tkey: F\n\tdescription: {}\n\n",
                "A".repeat(65_450)
            );
            sb.put("binds65k.txt", binds);
            sb.script(
                "hyprctl",
                "case \"$1\" in\nbinds) cat \"$CLAIM_CLI_ROOT/binds65k.txt\"; exit 0 ;;\nconfigerrors|reload) exit 0 ;;\nesac\nexit 1",
            );
            sb.script(
                "systemctl",
                "printf '%s\\n' \"$*\" >> \"$CLAIM_CLI_ROOT/systemctl.args\"; exit 0",
            );
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
        }
        "combined_mime_and_dock_stderr" => {
            sb.put("mime32k.txt", vec![b'M'; 32 * 1024]);
            sb.put("dock40k.txt", vec![b'D'; 40 * 1024]);
            sb.script(
                "xdg-mime",
                "if [ \"$1\" = query ] && [ \"$2\" = default ] && [ -p /dev/stderr ] && grep -q 'com.thisisgm.flea.desktop' \"$XDG_CONFIG_HOME/mimeapps.list\" 2>/dev/null; then\n cat \"$CLAIM_CLI_ROOT/mime32k.txt\" >&2\n [ \"$3\" = x-scheme-handler/trash ] && { printf 'rival.desktop\\n'; exit 0; }\nfi\nexec \"$CLAIM_CLI_REAL_XDG\" \"$@\"",
            );
            sb.script(
                "omarchy-dock",
                "cat \"$CLAIM_CLI_ROOT/dock40k.txt\" >&2; exit 1",
            );
        }
        other => panic!("unknown case: {other}"),
    }
}

fn run_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new(case);
    configure_case(&sb, case);
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let omarchy = if case == "slow_omarchy_icons_redraw" {
        sb.path("omarchy")
    } else {
        sb.path("missing")
    };
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture"])
        .env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("DBUS_SESSION_BUS_ADDRESS", bus),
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
            ("OMARCHY_PATH", omarchy),
            ("CLAIM_CLI_ROOT", sb.0.clone()),
            ("CLAIM_CLI_FLEA_BIN", flea_bin),
            ("CLAIM_CLI_REAL_XDG", find_real_xdg_mime()),
        ])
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
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "{case} failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "{case} did not run child:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn isolated_real_cli_completed_r20() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let mimeapps = root.join("config/mimeapps.list");
    let bindings = root.join("config/hypr/bindings.lua");
    let is_off = case == "packaged_picker_off_deadline";
    let init = if is_off { DESKTOP } else { "rival.desktop" };
    let mut claim = Claim {
        handler: init.into(),
        trash_handler: init.into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert_eq!(claim.start(), Some(!is_off));
    let started = Instant::now();
    let claim = completed(claim, flea_bin);
    let elapsed = started.elapsed();
    assert!(!claim.running, "{case}: claim.running must clear");
    let pair = (claim.handler.as_str(), claim.trash_handler.as_str());
    let err_note = || match &claim.note {
        Some((Text::Data(msg), Role::Error)) => msg.clone(),
        other => panic!("{case}: expected Role::Error note, got {other:?}"),
    };
    match case.as_str() {
        "concurrent_bindings_edit" => {
            let note = err_note();
            assert!(note.contains("modified concurrently"), "{note}");
            assert!(note.contains("left untouched"), "{note}");
            assert!(!note.contains("was removed"), "{note}");
            assert_eq!(fs::read_to_string(&bindings).unwrap(), USER_EDIT_BINDINGS);
        }
        "unchanged_bindings_rollback" => {
            assert!(err_note().contains("was removed"));
            assert_file_0600(&bindings, ORIGINAL_BINDINGS);
        }
        "packaged_picker_claim_deadline" => {
            let note = err_note();
            assert!(elapsed < Duration::from_secs(14), "{elapsed:?}; {note}");
            assert_ne!(note, "flea --default timed out");
            assert!(note.contains("timed out"), "{note}");
            let text = fs::read_to_string(&bindings).unwrap();
            assert!(text.contains("-- flea --default: begin"), "{text}");
            assert!(!text.contains("-- flea --picker: begin"), "{text}");
            assert_pids_dead(&root.join("hyprctl.pids"), 2);
        }
        "packaged_picker_off_deadline" => {
            assert!(elapsed < Duration::from_secs(14), "{elapsed:?}");
            assert!(!matches!(claim.note, Some((_, Role::Error))));
            let text = fs::read_to_string(&bindings).unwrap();
            assert!(!text.contains("-- flea --default: begin"), "{text}");
            assert!(!text.contains("-- flea --picker: begin"), "{text}");
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            assert_eq!(pair, ("rival.desktop", "rival.desktop"));
            assert_pids_dead(&root.join("hyprctl.pids"), 2);
        }
        "slow_omarchy_icons_redraw" => {
            let note = err_note();
            assert!(elapsed < Duration::from_secs(14), "{elapsed:?}; {note}");
            assert_ne!(note, "flea --default timed out");
            assert!(note.contains("omarchy-theme-set-icons"), "{note}");
            assert!(note.contains("timed out"), "{note}");
            assert!(!root.join("home/.config/omarchy/icons").exists());
            assert!(!root.join("state/flea/default-icons.txt").exists());
            assert!(!root.join("state/flea/default-icons.pending").exists());
            assert_pids_dead(&root.join("icons.pids"), 2);
        }
        "oversized_binds_and_route" => {
            assert!(!matches!(claim.note, Some((_, Role::Error))));
            assert_eq!(pair, (DESKTOP, DESKTOP));
            let args = fs::read_to_string(root.join("systemctl.args")).unwrap_or_default();
            assert!(args.contains("xdg-desktop-portal.service"), "{args:?}");
        }
        "combined_mime_and_dock_stderr" => {
            let note = err_note();
            assert_ne!(note, "flea --default output could not be read");
            assert!(note.contains("x-scheme-handler/trash"), "{note}");
            assert!(note.contains("still resolves to"), "{note}");
            assert_file_0600(&mimeapps, RIVAL_MIMEAPPS);
            assert_eq!(pair, ("rival.desktop", "rival.desktop"));
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn concurrent_bindings_edit_preserves_user_file_and_unchanged_rolls_back() {
    run_case("concurrent_bindings_edit");
    run_case("unchanged_bindings_rollback");
}

#[test]
fn packaged_picker_claim_shares_single_12s_deadline() {
    run_case("packaged_picker_claim_deadline");
}

#[test]
fn packaged_picker_off_shares_single_12s_deadline() {
    run_case("packaged_picker_off_deadline");
}

#[test]
fn slow_failing_omarchy_icons_redraw_rolls_back_within_shared_deadline() {
    run_case("slow_omarchy_icons_redraw");
}

#[test]
fn oversized_binds_route_and_combined_helper_stderr_stay_within_caps() {
    run_case("oversized_binds_and_route");
    run_case("combined_mime_and_dock_stderr");
}
