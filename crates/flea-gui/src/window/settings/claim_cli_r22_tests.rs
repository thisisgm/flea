// Real-CLI Settings completed() tests for R22 rollback order, FIFO reads, and path/stderr caps.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs::{self, File},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r22_tests::isolated_real_cli_completed_r22";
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
const DOCK_RECORD: &str =
    "# Written by `flea --default`; `flea --default off` removes it.\nfolio\n";
const ICONS_RECORD: &str = "# Written by `flea --default`; `flea --default off` removes it.\npapercraft/com.thisisgm.flea.svg.tpl e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n";
const DIRS: &str = "bin home config/hypr config/xdg-desktop-portal sysconfig data/applications data/dbus-1/services data/xdg-desktop-portal/portals sysdata/applications state/flea run tmp";
const PADDED_STATE_LEN: usize = 4085;
const TERMINAL_STDERR_CAP: usize = 12 * 1024;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r22-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r22 test\n");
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
        let text = format!("#!/bin/sh\n{body}\n");
        flea::executable_file::write(&self.0.join("bin").join(name), text.as_bytes(), 0o700)
            .unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let name = self.0.file_name().and_then(|n| n.to_str());
        if self.0.is_absolute()
            && self.0.join(".flea-test-sandbox").is_file()
            && name.is_some_and(|n| n.starts_with("flea-test-claim-r22-"))
        {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn write_0600(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn mkfifo(path: &Path) {
    assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
}

fn find_real_xdg_mime() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join("xdg-mime"))
        .find(|p| p.is_file())
        .expect("real xdg-mime must be installed")
}

fn seed_packaged_off(sb: &Sandbox, with_portals_conf: bool) {
    sb.put(PORTAL_PATH, PORTAL_BODY);
    write_0600(&sb.path("config/mimeapps.list"), FLEA_MIMEAPPS);
    write_0600(&sb.path("config/hypr/bindings.lua"), BOTH_BLOCKS);
    if with_portals_conf {
        sb.put(
            "config/xdg-desktop-portal/portals.conf",
            "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n",
        );
    }
    sb.script("hyprctl", "[ \"$1\" = reload ] && exit 0; exit 1");
    sb.script("systemctl", "exit 0");
    sb.script("busctl", "printf 'u 4\\n'; exit 0");
}

fn configure_case(sb: &Sandbox, case: &str) {
    match case {
        "duplicate_desktop_rollback" => {
            write_0600(&sb.path("config/mimeapps.list"), RIVAL_MIMEAPPS);
            sb.put("config/t-mimeapps.list", vec![b'\n'; 1024 * 1024]);
            let real = find_real_xdg_mime();
            sb.script(
                "xdg-mime",
                &format!(
                    concat!(
                        "if [ \"$1\" = query ] && [ \"$2\" = default ] && [ \"$3\" = x-scheme-handler/trash ]; then\n",
                        " c=$(cat \"$CLAIM_CLI_ROOT/q.n\" 2>/dev/null || echo 0); c=$((c+1)); printf '%s\\n' \"$c\" > \"$CLAIM_CLI_ROOT/q.n\"\n",
                        " if [ \"$c\" -eq 2 ]; then sleep 2; printf 'rival.desktop\\n'; exit 0; fi\n",
                        "fi\n",
                        "exec env XDG_CURRENT_DESKTOP=Test '{}' \"$@\""
                    ),
                    real.display()
                ),
            );
        }
        "fifo_portals_conf_off" => {
            seed_packaged_off(sb, false);
            mkfifo(&sb.path("config/xdg-desktop-portal/portals.conf"));
        }
        "fifo_filemanager1_service_off" => {
            seed_packaged_off(sb, true);
            mkfifo(&sb.path("data/dbus-1/services/org.freedesktop.FileManager1.service"));
        }
        "padded_state_lock_off" => {
            seed_packaged_off(sb, true);
            sb.put("state/flea/default-dock.txt", DOCK_RECORD);
            sb.put("state/flea/default-icons.txt", ICONS_RECORD);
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
    let desktop = if case == "duplicate_desktop_rollback" {
        vec!["T"; 60_000].join(":")
    } else {
        "Test".to_string()
    };
    let state_home = if case == "padded_state_lock_off" {
        let base = sb.0.to_str().unwrap();
        let slashes = PADDED_STATE_LEN - base.len() - "state".len();
        let padded = format!("{base}{}state", "/".repeat(slashes));
        assert_eq!(padded.len(), PADDED_STATE_LEN);
        PathBuf::from(padded)
    } else {
        sb.path("state")
    };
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
            ("HOME", sb.path("home")),
            ("TMPDIR", sb.path("tmp")),
            ("XDG_CONFIG_HOME", sb.path("config")),
            ("XDG_CONFIG_DIRS", sb.path("sysconfig")),
            ("XDG_DATA_HOME", sb.path("data")),
            ("XDG_DATA_DIRS", sb.path("sysdata")),
            ("XDG_STATE_HOME", state_home),
            ("XDG_RUNTIME_DIR", sb.path("run")),
            ("OMARCHY_PATH", sb.path("missing")),
            ("CLAIM_CLI_ROOT", sb.0.clone()),
            ("CLAIM_CLI_FLEA_BIN", flea_bin),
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

fn assert_blocks_removed(bindings: &Path) {
    let text = fs::read_to_string(bindings).unwrap();
    assert!(!text.contains("-- flea --default: begin"), "{text}");
    assert!(!text.contains("-- flea --picker: begin"), "{text}");
}

#[test]
fn isolated_real_cli_completed_r22() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let bindings = root.join("config/hypr/bindings.lua");
    let rivals = ("rival.desktop", "rival.desktop");
    match case.as_str() {
        "duplicate_desktop_rollback" => {
            let (done, elapsed) = run_completed(&flea_bin, false);
            assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default timed out");
            assert!(note.contains("still resolves to rival.desktop"), "{note}");
            let mimeapps = root.join("config/mimeapps.list");
            assert_eq!(fs::read_to_string(&mimeapps).unwrap(), RIVAL_MIMEAPPS);
            assert_eq!(
                fs::metadata(&mimeapps).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!((done.handler.as_str(), done.trash_handler.as_str()), rivals);
        }
        "fifo_portals_conf_off" => {
            let (done, elapsed) = run_completed(&flea_bin, true);
            assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default off timed out");
            assert!(note.contains("not a regular file"), "{note}");
            assert_blocks_removed(&bindings);
            assert_eq!((done.handler.as_str(), done.trash_handler.as_str()), rivals);
        }
        "fifo_filemanager1_service_off" => {
            let (done, elapsed) = run_completed(&flea_bin, true);
            assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default off timed out");
            assert!(note.contains("not a regular file"), "{note}");
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            assert_blocks_removed(&bindings);
            assert_eq!((done.handler.as_str(), done.trash_handler.as_str()), rivals);
        }
        "padded_state_lock_off" => {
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
            assert!(note.len() < 512, "len={}", note.len());
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            assert_blocks_removed(&bindings);
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn duplicate_desktop_tokens_rollback_before_shadow_scan() {
    run_case("duplicate_desktop_rollback");
}

#[test]
fn fifo_portals_conf_and_service_off_fail_fast_and_complete_independent_removals() {
    run_case("fifo_portals_conf_off");
    run_case("fifo_filemanager1_service_off");
}

#[test]
fn padded_state_home_preserves_lock_refusal_reason() {
    run_case("padded_state_lock_off");
}

#[test]
fn terminal_stdout_piped_stderr_stays_within_stderr_cap() {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("terminal_stderr_cap");
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let long_dir = format!("{}/{}", sb.0.display(), "a".repeat(8192));
    let stderr_file = sb.path("stderr.bin");
    let helper = concat!(
        "import errno, os, pty, subprocess, sys, threading\n",
        "m, s = pty.openpty()\n",
        "p = subprocess.Popen([sys.argv[1], '--default', 'off', '--no-udiskie'], stdin=subprocess.DEVNULL, stdout=s, stderr=subprocess.PIPE)\n",
        "os.close(s)\n",
        "def drain():\n",
        " try:\n",
        "  while os.read(m, 4096): pass\n",
        " except OSError as e:\n",
        "  if e.errno != errno.EIO: raise\n",
        " finally: os.close(m)\n",
        "t = threading.Thread(target=drain, daemon=True); t.start()\n",
        "err = p.stderr.read(); p.wait(timeout=20); t.join(timeout=5)\n",
        "open(sys.argv[2], 'wb').write(err)\n",
        "sys.exit(0 if p.returncode != 0 else 1)\n",
    );
    let out = Command::new("python3")
        .args(["-c", helper])
        .arg(&flea_bin)
        .arg(&stderr_file)
        .env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("XDG_DATA_HOME", long_dir.clone()),
            ("XDG_STATE_HOME", long_dir),
            ("XDG_CURRENT_DESKTOP", "Test".to_string()),
            ("LC_ALL", "C.UTF-8".to_string()),
        ])
        .envs([
            ("HOME", sb.path("home")),
            ("TMPDIR", sb.path("tmp")),
            ("XDG_CONFIG_HOME", sb.path("config")),
            ("XDG_CONFIG_DIRS", sb.path("sysconfig")),
            ("XDG_DATA_DIRS", sb.path("sysdata")),
            ("XDG_RUNTIME_DIR", sb.path("run")),
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "pty runner failed: {out:?}");
    let stderr = fs::read(&stderr_file).unwrap();
    assert!(stderr.len() <= TERMINAL_STDERR_CAP, "len={}", stderr.len());
    let text = String::from_utf8(stderr).expect("valid UTF-8 stderr");
    assert!(
        text.contains("systemctl --user restart xdg-desktop-portal"),
        "{text}"
    );
    assert!(
        text.contains("journalctl --user -u xdg-desktop-portal.service"),
        "{text}"
    );
}
