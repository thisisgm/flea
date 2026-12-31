// Real-CLI Settings completed() and off --no-udiskie tests for R25 bounded route undo first and deferred key reload.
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

const CHILD: &str = "window::settings::claim::cli_r25_tests::isolated_real_cli_completed_r25";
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
const BARE_ROUTE: &str = "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
const ICONS_RECORD: &str = "# Written by `flea --default`; `flea --default off` removes it.\npapercraft/com.thisisgm.flea.svg.tpl e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n";
const ICON_REL: &str = "home/.config/omarchy/icons/papercraft/com.thisisgm.flea.svg.tpl";
const DIRS: &str = "bin home/.config/omarchy/icons/papercraft config/hypr config/xdg-desktop-portal sysconfig data/applications data/xdg-desktop-portal/portals sysdata/applications state/flea run tmp";

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r25-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r25 test\n");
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
            && name.is_some_and(|n| n.starts_with("flea-test-claim-r25-"))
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

fn seed_off_base(sb: &Sandbox) {
    write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
    write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
    sb.put("config/xdg-desktop-portal/portals.conf", BARE_ROUTE);
    sb.script("xdg-mime", "printf 'rival.desktop\\n'; exit 0");
    sb.script("systemctl", "exit 0");
    sb.script("busctl", "printf 'u 4\\n'; exit 0");
}

fn apply_sandbox_env(cmd: &mut Command, sb: &Sandbox, desktop: &str, config_dirs: &OsString) {
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    cmd.env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("DBUS_SESSION_BUS_ADDRESS", bus),
            ("XDG_CURRENT_DESKTOP", desktop.to_string()),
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
            ("CLAIM_CLI_ROOT", sb.0.clone().into_os_string()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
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

fn assert_stdout_order(stdout: &str, markers: &[&str]) {
    let mut prev = 0usize;
    for marker in markers {
        let pos = stdout[prev..]
            .find(marker)
            .map(|offset| prev + offset)
            .unwrap_or_else(|| panic!("missing {marker:?} after byte {prev} in:\n{stdout}"));
        prev = pos + marker.len();
    }
}

fn assert_both_blocks_removed(path: &Path) {
    let bindings = fs::read_to_string(path).unwrap();
    assert!(!bindings.contains("-- flea --default: begin"), "{bindings}");
    assert!(!bindings.contains("-- flea --picker: begin"), "{bindings}");
}

fn assert_portal_removed_first(
    portal_dir: &Path,
    dir_before: SystemTime,
    start_wall: SystemTime,
    end_wall: SystemTime,
) {
    assert!(!portal_dir.join("portals.conf").exists());
    let dir_mtime = fs::metadata(portal_dir).unwrap().modified().unwrap();
    assert!(dir_mtime > dir_before, "portal dir mtime did not advance");
    let routing_elapsed = dir_mtime
        .duration_since(start_wall)
        .unwrap_or(Duration::ZERO);
    assert!(
        routing_elapsed < Duration::from_millis(200),
        "routing_elapsed={routing_elapsed:?}"
    );
    assert!(
        end_wall.duration_since(dir_mtime).unwrap_or(Duration::ZERO) >= Duration::from_secs(5),
        "portal removal was not ahead of later waits"
    );
}

fn run_off_no_udiskie_cli(
    sb: &Sandbox,
    flea_bin: &Path,
    desktop: &str,
    config_dirs: &OsString,
) -> (Output, SystemTime, SystemTime, Duration) {
    std::thread::sleep(Duration::from_millis(25));
    let start_wall = SystemTime::now();
    let started = Instant::now();
    let mut cmd = Command::new(flea_bin);
    cmd.args(["--default", "off", "--no-udiskie"]);
    apply_sandbox_env(&mut cmd, sb, desktop, config_dirs);
    let out = cmd.output().unwrap();
    (out, start_wall, SystemTime::now(), started.elapsed())
}

fn run_completed_off(flea_bin: &Path) -> (Claim, Duration) {
    let mut claim = Claim {
        handler: DESKTOP.into(),
        trash_handler: DESKTOP.into(),
        packaged: true,
        probed: true,
        ..Claim::default()
    };
    assert_eq!(claim.start(), Some(false));
    let started = Instant::now();
    let done = completed(claim, flea_bin.to_path_buf());
    assert!(!done.running, "claim.running must clear");
    (done, started.elapsed())
}

fn run_isolated_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new(case);
    match case {
        "slow_9s_reload_owned_icon_off" => {
            seed_off_base(&sb);
            sb.put("state/flea/default-icons.txt", ICONS_RECORD);
            sb.put(ICON_REL, "");
            sb.script("omarchy-theme-set-icons", "exit 0");
            sb.script(
                "systemctl",
                "printf '%s\\n' \"$*\" >> \"$CLAIM_CLI_ROOT/systemctl.args\"; exit 0",
            );
            sb.script(
                "hyprctl",
                "[ \"$1\" = reload ] || exit 1\nc=$(cat \"$CLAIM_CLI_ROOT/r.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/r.n\"\nif [ \"$c\" -eq 1 ]; then\n [ -e \"$CLAIM_CLI_ROOT/config/xdg-desktop-portal/portals.conf\" ] && echo present > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\" || echo absent > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\"\n sleep 9\nfi\nexit 0",
            );
        }
        other => panic!("unknown case: {other}"),
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", CHILD, "--nocapture"]);
    let sysconfig = sb.path("sysconfig").into_os_string();
    apply_sandbox_env(&mut cmd, &sb, "Test", &sysconfig);
    cmd.env("CLAIM_CLI_CASE", case)
        .env("CLAIM_CLI_FLEA_BIN", flea_bin);
    let mut child = cmd.spawn().unwrap();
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
fn isolated_real_cli_completed_r25() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    match case.as_str() {
        "slow_9s_reload_owned_icon_off" => {
            let (done, elapsed) = run_completed_off(&flea_bin);
            assert!(done.note.is_none(), "got {:?}", done.note);
            assert!(elapsed < Duration::from_secs(12), "{elapsed:?}");
            assert!(!root.join(ICON_REL).exists(), "icon template remained");
            assert!(!root.join("state/flea/default-icons.txt").exists());
            assert!(root.join("state/flea/default-icons.off").is_file());
            assert_both_blocks_removed(&root.join("config/hypr/bindings.lua"));
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            let before = fs::read_to_string(root.join("portal.before.hyprctl")).unwrap();
            assert_eq!(before.trim(), "absent", "portal must go before reload");
            let args = fs::read_to_string(root.join("systemctl.args")).unwrap_or_default();
            assert!(args.contains("xdg-desktop-portal.service"), "{args:?}");
            assert_eq!(
                (done.handler.as_str(), done.trash_handler.as_str()),
                ("rival.desktop", "rival.desktop")
            );
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn slow_9s_hyprctl_reload_off_removes_owned_icon_and_restarts_portal() {
    run_isolated_case("slow_9s_reload_owned_icon_off");
}

#[test]
fn off_no_udiskie_slow_reload_removes_portal_before_hyprctl_and_keeps_order() {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("off-slow-reload");
    seed_off_base(&sb);
    let portal_dir = sb.path("config/xdg-desktop-portal");
    let dir_before = fs::metadata(&portal_dir).unwrap().modified().unwrap();
    sb.script(
        "hyprctl",
        "[ \"$1\" = reload ] || exit 1\nc=$(cat \"$CLAIM_CLI_ROOT/r.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/r.n\"\nif [ \"$c\" -eq 1 ]; then\n [ -e \"$CLAIM_CLI_ROOT/config/xdg-desktop-portal/portals.conf\" ] && echo present > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\" || echo absent > \"$CLAIM_CLI_ROOT/portal.before.hyprctl\"\n printf '%s\\n' \"$$\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"\n sleep 20 >/dev/null 2>&1 & sp=$!; printf '%s\\n' \"$sp\" >> \"$CLAIM_CLI_ROOT/hyprctl.pids\"; wait \"$sp\"\nfi\nexit 0",
    );
    let sysconfig = sb.path("sysconfig").into_os_string();
    let (out, start_wall, end_wall, elapsed) =
        run_off_no_udiskie_cli(&sb, &flea_bin, "Test", &sysconfig);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "rc={:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        out.status
    );
    assert!(elapsed < Duration::from_secs(13), "{elapsed:?}");
    assert_eq!(
        fs::read_to_string(sb.path("portal.before.hyprctl"))
            .unwrap()
            .trim(),
        "absent"
    );
    assert_portal_removed_first(&portal_dir, dir_before, start_wall, end_wall);
    assert_both_blocks_removed(&sb.path("config/hypr/bindings.lua"));
    assert_stdout_order(
        &stdout,
        &[
            "inode/directory:",
            "keys:",
            "org.freedesktop.impl.portal.FileChooser:",
            "window:",
            "xdg-desktop-portal",
        ],
    );
    assert_pids_dead(&sb.path("hyprctl.pids"), 2);
}

#[test]
fn off_no_udiskie_mime_timeout_and_lock_removes_portal_first_and_keeps_order() {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("off-mime-lock");
    seed_off_base(&sb);
    let portal_dir = sb.path("config/xdg-desktop-portal");
    let dir_before = fs::metadata(&portal_dir).unwrap().modified().unwrap();
    sb.script("hyprctl", "[ \"$1\" = reload ] && exit 0; exit 1");
    let desktop = (0..20_000)
        .map(|i| format!("t{i:04x}"))
        .collect::<Vec<_>>()
        .join(":");
    let config_dirs: OsString = (0..10_000)
        .map(|i| format!("/no/r{i:04x}"))
        .collect::<Vec<_>>()
        .join(":")
        .into();
    let lock_file = File::options()
        .custom_flags(flea::oflags::O_DIRECTORY)
        .read(true)
        .open(sb.path("state/flea"))
        .unwrap();
    lock_file.lock().unwrap();
    let (out, start_wall, end_wall, elapsed) =
        run_off_no_udiskie_cli(&sb, &flea_bin, &desktop, &config_dirs);
    drop(lock_file);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected refusal, got {out:?}");
    assert!(elapsed < Duration::from_secs(13), "{elapsed:?}");
    assert_portal_removed_first(&portal_dir, dir_before, start_wall, end_wall);
    let mimeapps = sb.path("config/mimeapps.list");
    assert_eq!(fs::read_to_string(&mimeapps).unwrap(), FLEA_MIMEAPPS);
    assert_eq!(mode_of(&mimeapps), 0o600);
    assert_both_blocks_removed(&sb.path("config/hypr/bindings.lua"));
    assert!(
        stderr.contains("timed out validating external MIME resolver files"),
        "stderr:\n{stderr}"
    );
    assert_stdout_order(
        &stdout,
        &[
            "org.freedesktop.FileManager1:",
            "keys:",
            "org.freedesktop.impl.portal.FileChooser:",
            "window:",
            "xdg-desktop-portal",
        ],
    );
}
