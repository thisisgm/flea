// Real-CLI Settings completed() tests for R24 reserved portal undo budget and exact-byte root dedup.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    ffi::OsString,
    fs::{self, File},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r24_tests::isolated_real_cli_completed_r24";
const RIVAL_MIMEAPPS: &str =
    "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n";
const FLEA_MIMEAPPS: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;rival.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;rival.desktop;\n";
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
const VENDOR_HIGH: &str =
    "[preferred]\ndefault=vendor_high\norg.freedesktop.impl.portal.Secret=vendor_secret\n";
const FALLBACK_LOW: &str =
    "[preferred]\ndefault=fallback_low\norg.freedesktop.impl.portal.Secret=fallback_secret\n";
const DIRS: &str = "bin home config/hypr config/xdg-desktop-portal sysconfig vendor/xdg-desktop-portal fallback/xdg-desktop-portal data/applications data/xdg-desktop-portal/portals sysdata/applications state/flea run tmp";
const PADDED_VENDOR_LEN: usize = 4064;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r24-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r24 test\n");
        sb.put("data/applications/com.thisisgm.flea.desktop", DESKTOP_BODY);
        sb.put("sysdata/applications/rival.desktop", DESKTOP_BODY);
        sb.put(PORTAL_PATH, PORTAL_BODY);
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
        let text = format!("#!/bin/sh\n{body}\n");
        flea::executable_file::write(&self.0.join("bin").join(name), text.as_bytes(), 0o700)
            .unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if let Ok(raw) = fs::read_to_string(self.0.join("hyprctl.pids")) {
            for pid in raw.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
                let _ = flea::procsignal::signal_group(pid, flea::forkjail::SIGKILL);
                let _ = flea::procsignal::signal_process(pid, flea::forkjail::SIGKILL);
            }
        }
        let name = self.0.file_name().and_then(|n| n.to_str());
        if self.0.is_absolute()
            && self.0.join(".flea-test-sandbox").is_file()
            && name.is_some_and(|n| n.starts_with("flea-test-claim-r24-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn write_0600(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn padded_dir(base: &Path, leaf: &str, target_len: usize) -> PathBuf {
    let base_str = base.to_str().unwrap();
    let slashes = target_len
        .checked_sub(base_str.len() + leaf.len())
        .expect("target_len > base + leaf");
    let padded = format!("{base_str}{}{leaf}", "/".repeat(slashes));
    assert_eq!(padded.len(), target_len);
    PathBuf::from(padded)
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

fn run_picker_cli(sb: &Sandbox, flea_bin: &Path, config_dirs: &OsString) -> Output {
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    Command::new(flea_bin)
        .arg("--picker")
        .env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("DBUS_SESSION_BUS_ADDRESS", bus),
            ("XDG_CURRENT_DESKTOP", "Test".to_string()),
            ("LC_ALL", "C.UTF-8".to_string()),
        ])
        .envs([
            ("HOME", sb.path("home").into_os_string()),
            ("TMPDIR", sb.path("tmp").into_os_string()),
            ("XDG_CONFIG_HOME", sb.path("config").into_os_string()),
            ("XDG_CONFIG_DIRS", config_dirs.clone()),
            ("XDG_DATA_HOME", sb.path("data").into_os_string()),
            ("XDG_DATA_DIRS", sb.path("sysdata").into_os_string()),
            ("XDG_STATE_HOME", sb.path("state").into_os_string()),
            ("XDG_RUNTIME_DIR", sb.path("run").into_os_string()),
            ("OMARCHY_PATH", sb.path("missing").into_os_string()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
}

fn run_isolated_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new(case);
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    let mut desktop = "Test".to_string();
    let mut config_dirs = sb.path("sysconfig").into_os_string();
    match case {
        "slow_first_hyprctl_reload_off" => {
            write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
            write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
            sb.put(
                "config/xdg-desktop-portal/portals.conf",
                "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n",
            );
            sb.script("xdg-mime", "printf 'rival.desktop\\n'; exit 0");
            sb.script(
                "systemctl",
                "printf '%s\\n' \"$*\" >> \"$CLAIM_CLI_ROOT/systemctl.args\"; exit 0",
            );
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
            sb.script(
                "hyprctl",
                "[ \"$1\" = reload ] || exit 1\nc=$(cat \"$CLAIM_CLI_ROOT/r.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/r.n\"\nif [ \"$c\" -eq 1 ]; then\n [ -e \"$CLAIM_CLI_ROOT/config/xdg-desktop-portal/portals.conf\" ] && echo present > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\" || echo absent > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\"\n printf '%s\\n' \"$$\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"\n sleep 20 >/dev/null 2>&1 & sp=$!; printf '%s\\n' \"$sp\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"; wait \"$sp\"\nfi\nexit 0",
            );
        }
        "mime_timeout_held_lock_off" => {
            write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
            write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
            sb.put(
                "config/xdg-desktop-portal/portals.conf",
                "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n",
            );
            sb.script("xdg-mime", "printf 'rival.desktop\\n'; exit 0");
            sb.script("hyprctl", "[ \"$1\" = reload ] && exit 0; exit 1");
            sb.script("systemctl", "exit 0");
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
            desktop = (0..20_000)
                .map(|i| format!("t{i:04x}"))
                .collect::<Vec<_>>()
                .join(":");
            config_dirs = (0..10_000)
                .map(|i| format!("/no/r{i:04x}"))
                .collect::<Vec<_>>()
                .join(":")
                .into();
        }
        "padded_vendor_root_claim" => {
            write_0600(&sb.path("config/mimeapps.list"), RIVAL_MIMEAPPS);
            sb.put("vendor/xdg-desktop-portal/test-portals.conf", VENDOR_HIGH);
            sb.put(
                "fallback/xdg-desktop-portal/test-portals.conf",
                FALLBACK_LOW,
            );
            sb.script("systemctl", "exit 0");
            sb.script("busctl", "printf 'u 4\\n'; exit 0");
            let padded = padded_dir(&sb.0, "vendor", PADDED_VENDOR_LEN);
            let short = sb.path("vendor");
            let fallback = sb.path("fallback");
            config_dirs = std::env::join_paths([padded, short, fallback]).unwrap();
        }
        other => panic!("unknown case: {other}"),
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture"])
        .env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("DBUS_SESSION_BUS_ADDRESS", bus),
            ("XDG_CURRENT_DESKTOP", desktop),
            ("LC_ALL", "C.UTF-8".to_string()),
            ("CLAIM_CLI_CASE", case.to_string()),
        ])
        .envs([
            ("HOME", sb.path("home").into_os_string()),
            ("TMPDIR", sb.path("tmp").into_os_string()),
            ("XDG_CONFIG_HOME", sb.path("config").into_os_string()),
            ("XDG_CONFIG_DIRS", config_dirs),
            ("XDG_DATA_HOME", sb.path("data").into_os_string()),
            ("XDG_DATA_DIRS", sb.path("sysdata").into_os_string()),
            ("XDG_STATE_HOME", sb.path("state").into_os_string()),
            ("XDG_RUNTIME_DIR", sb.path("run").into_os_string()),
            ("OMARCHY_PATH", sb.path("missing").into_os_string()),
            ("CLAIM_CLI_ROOT", sb.0.clone().into_os_string()),
            ("CLAIM_CLI_FLEA_BIN", flea_bin.into_os_string()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        assert!(start.elapsed() <= Duration::from_secs(25), "{case} hung");
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{case} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn isolated_real_cli_completed_r24() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    match case.as_str() {
        "slow_first_hyprctl_reload_off" => {
            let (done, elapsed) = run_completed(&flea_bin, true);
            assert!(elapsed < Duration::from_secs(13), "{elapsed:?}");
            assert!(done.note.is_none(), "got {:?}", done.note);
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            let before = fs::read_to_string(root.join("portal.before.hyprctl")).unwrap();
            assert_eq!(
                before.trim(),
                "absent",
                "portals.conf must go before reload"
            );
            let bindings = fs::read_to_string(root.join("config/hypr/bindings.lua")).unwrap();
            assert!(!bindings.contains("-- flea --default: begin"), "{bindings}");
            assert!(!bindings.contains("-- flea --picker: begin"), "{bindings}");
            assert_eq!(
                (done.handler.as_str(), done.trash_handler.as_str()),
                ("rival.desktop", "rival.desktop")
            );
            assert_pids_dead(&root.join("hyprctl.pids"), 2);
            let args = fs::read_to_string(root.join("systemctl.args")).unwrap_or_default();
            assert!(args.contains("xdg-desktop-portal.service"), "{args:?}");
        }
        "mime_timeout_held_lock_off" => {
            let lock_file = File::options()
                .custom_flags(flea::oflags::O_DIRECTORY)
                .read(true)
                .open(root.join("state/flea"))
                .unwrap();
            lock_file.lock().unwrap();
            let (done, elapsed) = run_completed(&flea_bin, true);
            drop(lock_file);
            assert!(elapsed < Duration::from_secs(13), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default off timed out");
            assert!(
                note.contains("timed out validating external MIME resolver files"),
                "{note}"
            );
            assert!(!note.contains("portal configuration"), "{note}");
            let mimeapps = root.join("config/mimeapps.list");
            assert_eq!(fs::read_to_string(&mimeapps).unwrap(), FLEA_MIMEAPPS);
            assert_eq!(mode_of(&mimeapps), 0o600);
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            let bindings = fs::read_to_string(root.join("config/hypr/bindings.lua")).unwrap();
            assert!(!bindings.contains("-- flea --default: begin"), "{bindings}");
            assert!(!bindings.contains("-- flea --picker: begin"), "{bindings}");
        }
        "padded_vendor_root_claim" => {
            let (done, elapsed) = run_completed(&flea_bin, false);
            assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
            assert!(done.note.is_none(), "got {:?}", done.note);
            let user_conf = root.join("config/xdg-desktop-portal/test-portals.conf");
            let text = fs::read_to_string(&user_conf).expect("desktop portal override created");
            assert!(text.contains("default=vendor_high\n"), "{text}");
            assert!(
                text.contains("org.freedesktop.impl.portal.Secret=vendor_secret\n"),
                "{text}"
            );
            assert!(
                text.contains("org.freedesktop.impl.portal.FileChooser=flea;gtk\n"),
                "{text}"
            );
            assert!(!text.contains("fallback_low"), "{text}");
            assert!(!text.contains("fallback_secret"), "{text}");
            let (off, _) = run_completed(&flea_bin, true);
            assert!(off.note.is_none(), "got {:?}", off.note);
            assert!(!user_conf.exists());
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn slow_first_hyprctl_reload_off_still_releases_portal_and_both_blocks() {
    run_isolated_case("slow_first_hyprctl_reload_off");
}

#[test]
fn mime_timeout_and_held_state_lock_off_still_releases_portal_and_both_blocks() {
    run_isolated_case("mime_timeout_held_lock_off");
}

#[test]
fn padded_vendor_root_before_short_preserves_high_priority_portal_routes() {
    run_isolated_case("padded_vendor_root_claim");

    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("padded-two-roots");
    sb.put("vendor/xdg-desktop-portal/test-portals.conf", VENDOR_HIGH);
    sb.script("systemctl", "exit 0");
    let padded = padded_dir(&sb.0, "vendor", PADDED_VENDOR_LEN);
    let two_roots = std::env::join_paths([padded, sb.path("vendor")]).unwrap();
    let out = run_picker_cli(&sb, &flea_bin, &two_roots);
    assert!(out.status.success(), "two-root --picker failed: {out:?}");
    let desktop_conf = sb.path("config/xdg-desktop-portal/test-portals.conf");
    assert!(desktop_conf.is_file(), "must write test-portals.conf");
    assert!(!sb.path("config/xdg-desktop-portal/portals.conf").exists());
    let text = fs::read_to_string(&desktop_conf).unwrap();
    assert!(text.contains("default=vendor_high\n"), "{text}");
    assert!(text.contains("Secret=vendor_secret\n"), "{text}");
    assert!(text.contains("FileChooser=flea;gtk\n"), "{text}");
}
