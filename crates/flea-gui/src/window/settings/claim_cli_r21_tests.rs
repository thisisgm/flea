// Real-CLI Settings completed() tests for R21 bindings size cap, state locks, and stream caps.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs::{self, File},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r21_tests::isolated_real_cli_completed_r21";
const RIVAL_MIMEAPPS: &str =
    "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n";
const FLEA_MIMEAPPS: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;rival.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;rival.desktop;\n";
const SEED_BINDINGS: &str =
    "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'rival' })\n";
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
const DOCK_RECORD: &str =
    "# Written by `flea --default`; `flea --default off` removes it.\nfolio\n";
const ICONS_RECORD: &str = "# Written by `flea --default`; `flea --default off` removes it.\npapercraft/com.thisisgm.flea.svg.tpl e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n";
const DIRS: &str = "bin home config/hypr config/xdg-desktop-portal sysconfig data/applications data/xdg-desktop-portal/portals sysdata/applications state/flea run tmp";
const MAX_BINDINGS: usize = 1024 * 1024;
const KEY_BLOCK_LEN: usize = 408;
const PICKER_BLOCK_LEN: usize = 189;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r21-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r21 test\n");
        sb.put("data/applications/com.thisisgm.flea.desktop", DESKTOP_BODY);
        sb.put("sysdata/applications/rival.desktop", DESKTOP_BODY);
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
        let name = self.0.file_name().and_then(|n| n.to_str());
        if self.0.is_absolute()
            && self.0.join(".flea-test-sandbox").is_file()
            && name.is_some_and(|n| n.starts_with("flea-test-claim-r21-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn write_0600(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn mode_0600(path: &Path) {
    let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

fn assert_file_0600(path: &Path, expected: &str) {
    assert_eq!(fs::read_to_string(path).unwrap(), expected);
    mode_0600(path);
}

fn padded_bindings(total_bytes: usize) -> String {
    let rem = total_bytes - SEED_BINDINGS.len() - 4;
    let out = format!("{SEED_BINDINGS}-- {}\n", "p".repeat(rem));
    assert_eq!(out.len(), total_bytes);
    out
}

fn configure_case(sb: &Sandbox, case: &str) {
    match case {
        "key_one_byte_over" | "key_exact_fit_rollback" => {
            write_0600(&sb.path("config/mimeapps.list"), RIVAL_MIMEAPPS);
            let target = if case == "key_one_byte_over" {
                MAX_BINDINGS - KEY_BLOCK_LEN + 1
            } else {
                MAX_BINDINGS - KEY_BLOCK_LEN
            };
            let body = padded_bindings(target);
            write_0600(&sb.path("config/hypr/bindings.lua"), &body);
            sb.script(
                "hyprctl",
                "case \"$1\" in\nconfigerrors)\n c=$(cat \"$CLAIM_CLI_ROOT/h.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/h.n\"\n [ \"$c\" -eq 1 ] && exit 0\n printf 'syntax error\\n'; exit 0 ;;\nbinds|reload) exit 0 ;;\nesac\nexit 1",
            );
        }
        "picker_one_byte_over" | "picker_exact_fit_roundtrip" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            write_0600(&sb.path("config/mimeapps.list"), RIVAL_MIMEAPPS);
            let target = if case == "picker_one_byte_over" {
                MAX_BINDINGS - KEY_BLOCK_LEN - PICKER_BLOCK_LEN + 1
            } else {
                MAX_BINDINGS - KEY_BLOCK_LEN - PICKER_BLOCK_LEN
            };
            let body = padded_bindings(target);
            write_0600(&sb.path("config/hypr/bindings.lua"), &body);
            sb.script(
                "hyprctl",
                "case \"$1\" in\nconfigerrors)\n if [ -e \"$CLAIM_CLI_ROOT/fail-picker\" ]; then\n  c=$(cat \"$CLAIM_CLI_ROOT/h.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/h.n\"\n  [ \"$c\" -eq 4 ] && { printf 'picker error\\n'; exit 0; }\n fi\n exit 0 ;;\nbinds|reload) exit 0 ;;\nesac\nexit 1",
            );
            sb.script("systemctl", "exit 0");
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
        }
        "held_state_lock_off" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
            write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
            sb.put(
                "config/xdg-desktop-portal/portals.conf",
                "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n",
            );
            sb.put("state/flea/default-dock.txt", DOCK_RECORD);
            sb.put("state/flea/default-icons.txt", ICONS_RECORD);
            sb.script("hyprctl", "[ \"$1\" = reload ] && exit 0; exit 1");
            sb.script("systemctl", "exit 0");
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
        }
        "two_hundred_portal_files_off" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
            write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
            write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
            let route = "r".repeat(300);
            let body = format!(
                "[preferred]\n# flea replaced: org.freedesktop.impl.portal.FileChooser={route}\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n"
            );
            for i in 0..200 {
                let rel = format!("config/xdg-desktop-portal/d{i:03}-portals.conf");
                sb.put(&rel, &body);
            }
            sb.script("hyprctl", "[ \"$1\" = reload ] && exit 0; exit 1");
            sb.script(
                "systemctl",
                "printf '%s\\n' \"$*\" >> \"$CLAIM_CLI_ROOT/systemctl.args\"; exit 0",
            );
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
        }
        "oversized_menu_prefix_off" => {
            write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
            write_0600(&sb.path("config/hypr/bindings.lua"), SEED_BINDINGS);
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
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", CHILD, "--nocapture"])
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
            ("OMARCHY_PATH", sb.path("missing")),
            ("CLAIM_CLI_ROOT", sb.0.clone()),
            ("CLAIM_CLI_FLEA_BIN", flea_bin),
        ]);
    if case == "oversized_menu_prefix_off" {
        cmd.env("XDG_MENU_PREFIX", format!("/{}", "a".repeat(65_535)));
    }
    let mut child = cmd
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
            panic!("{case} hung");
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

fn run_completed(flea_bin: &Path, is_off: bool) -> (Claim, Duration) {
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
    let done = completed(claim, flea_bin.to_path_buf());
    assert!(!done.running, "claim.running must clear");
    (done, started.elapsed())
}

fn expect_error(case: &str, claim: &Claim) -> String {
    match &claim.note {
        Some((Text::Data(msg), Role::Error)) => msg.clone(),
        other => panic!("{case}: expected Role::Error note, got {other:?}"),
    }
}

#[test]
fn isolated_real_cli_completed_r21() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let bindings = root.join("config/hypr/bindings.lua");
    match case.as_str() {
        "key_one_byte_over" => {
            let prior = padded_bindings(MAX_BINDINGS - KEY_BLOCK_LEN + 1);
            let (done, _) = run_completed(&flea_bin, false);
            let note = expect_error(&case, &done);
            assert!(note.contains("1 MiB"), "{note}");
            assert_file_0600(&bindings, &prior);
        }
        "key_exact_fit_rollback" => {
            let prior = padded_bindings(MAX_BINDINGS - KEY_BLOCK_LEN);
            let (done, _) = run_completed(&flea_bin, false);
            let note = expect_error(&case, &done);
            assert!(note.contains("was removed"), "{note}");
            assert_file_0600(&bindings, &prior);
        }
        "picker_one_byte_over" => {
            let (done, _) = run_completed(&flea_bin, false);
            let note = expect_error(&case, &done);
            assert!(note.contains("1 MiB"), "{note}");
            let text = fs::read_to_string(&bindings).unwrap();
            assert_eq!(text.len(), MAX_BINDINGS - PICKER_BLOCK_LEN + 1);
            assert!(text.contains("-- flea --default: begin"), "{text}");
            assert!(!text.contains("-- flea --picker: begin"), "{text}");
            mode_0600(&bindings);
        }
        "picker_exact_fit_roundtrip" => {
            let prior = padded_bindings(MAX_BINDINGS - KEY_BLOCK_LEN - PICKER_BLOCK_LEN);
            fs::write(root.join("fail-picker"), "").unwrap();
            let (rb, _) = run_completed(&flea_bin, false);
            assert!(expect_error(&case, &rb).contains("was removed"));
            let after_rb = fs::read_to_string(&bindings).unwrap();
            assert_eq!(after_rb.len(), MAX_BINDINGS - PICKER_BLOCK_LEN);
            assert!(after_rb.contains("-- flea --default: begin"));
            assert!(!after_rb.contains("-- flea --picker: begin"));
            mode_0600(&bindings);

            fs::remove_file(root.join("fail-picker")).unwrap();
            let (ok, _) = run_completed(&flea_bin, false);
            assert!(!matches!(ok.note, Some((_, Role::Error))), "{:?}", ok.note);
            let full = fs::read_to_string(&bindings).unwrap();
            assert_eq!(full.len(), MAX_BINDINGS);
            assert!(full.contains("-- flea --picker: begin"));

            let (off, _) = run_completed(&flea_bin, true);
            assert!(!matches!(off.note, Some((_, Role::Error))));
            assert_file_0600(&bindings, &prior);
        }
        "held_state_lock_off" => {
            let lock_file = File::options()
                .custom_flags(flea::oflags::O_DIRECTORY)
                .read(true)
                .open(root.join("state/flea"))
                .unwrap();
            lock_file.lock().unwrap();
            let (done, elapsed) = run_completed(&flea_bin, true);
            drop(lock_file);
            assert!(elapsed < Duration::from_secs(12), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default off timed out");
            assert!(note.contains("could not be locked"), "{note}");
            assert!(note.contains("state lock"), "{note}");
            let dock = fs::read_to_string(root.join("state/flea/default-dock.txt")).unwrap();
            let icons = fs::read_to_string(root.join("state/flea/default-icons.txt")).unwrap();
            assert_eq!(dock, DOCK_RECORD);
            assert_eq!(icons, ICONS_RECORD);
            assert!(!root.join("state/flea/icons-off.txt").exists());
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            let text = fs::read_to_string(&bindings).unwrap();
            assert!(!text.contains("-- flea --default: begin"), "{text}");
            assert!(!text.contains("-- flea --picker: begin"), "{text}");
            let pair = (done.handler.as_str(), done.trash_handler.as_str());
            assert_eq!(pair, ("rival.desktop", "rival.desktop"));
        }
        "two_hundred_portal_files_off" => {
            let (done, _) = run_completed(&flea_bin, true);
            assert!(done.note.is_none(), "got {:?}", done.note);
            let pair = (done.handler.as_str(), done.trash_handler.as_str());
            assert_eq!(pair, ("rival.desktop", "rival.desktop"));
            let expected = format!(
                "[preferred]\norg.freedesktop.impl.portal.FileChooser={}\n",
                "r".repeat(300)
            );
            for i in 0..200 {
                let p = root.join(format!("config/xdg-desktop-portal/d{i:03}-portals.conf"));
                assert_eq!(fs::read_to_string(&p).unwrap(), expected, "d{i:03}");
            }
            let args = fs::read_to_string(root.join("systemctl.args")).unwrap_or_default();
            assert!(args.contains("xdg-desktop-portal.service"), "{args:?}");
        }
        "oversized_menu_prefix_off" => {
            let (done, _) = run_completed(&flea_bin, true);
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default output could not be read");
            assert!(note.contains("XDG_MENU_PREFIX"), "{note}");
            assert!(note.contains("escapes the applications"), "{note}");
            assert!(note.len() < 1024, "len={}", note.len());
            assert_file_0600(&root.join("config/mimeapps.list"), FLEA_MIMEAPPS);
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn oversized_bindings_refuse_before_write_and_exact_1_mib_roundtrips() {
    run_case("key_one_byte_over");
    run_case("key_exact_fit_rollback");
    run_case("picker_one_byte_over");
    run_case("picker_exact_fit_roundtrip");
}

#[test]
fn held_state_lock_fails_within_deadline_and_still_releases_chooser() {
    run_case("held_state_lock_off");
}

#[test]
fn two_hundred_portal_files_off_succeeds_under_cap_and_restarts_portal() {
    run_case("two_hundred_portal_files_off");
}

#[test]
fn oversized_xdg_menu_prefix_refusal_stays_actionable_under_cap() {
    run_case("oversized_menu_prefix_off");
}
