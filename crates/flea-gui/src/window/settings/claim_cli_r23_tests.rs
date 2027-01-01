// Real-CLI Settings completed() and CLI tests for R23 1 MiB guards, bounded paths, and deadline walks.
use super::*;
use crate::g2::settings_pages::claim::DESKTOP;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const CHILD: &str = "window::settings::claim::cli_r23_tests::isolated_real_cli_completed_r23";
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
const SERVICE_MARK: &str = "# Written by `flea --default`; `flea --default off` removes it.";
const PACKAGED_SVC_REL: &str = "sysdata/dbus-1/services/com.thisisgm.flea.FileManager1.service";
const USER_SVC_REL: &str = "data/dbus-1/services/org.freedesktop.FileManager1.service";
const DIRS: &str = "bin home config/hypr config/xdg-desktop-portal sysconfig data/applications data/dbus-1/services data/xdg-desktop-portal/portals sysdata/applications sysdata/dbus-1/services state/flea run tmp";
const ONE_MIB: usize = 1024 * 1024;
const PADDED_STATE_DOCK_LEN: usize = 4073;
const PADDED_CONFIG_UDISKIE_LEN: usize = 4075;

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(case: &str) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "flea-test-claim-r23-{case}-{}-{}",
            std::process::id(),
            now.as_nanos()
        ));
        for dir in DIRS.split_whitespace() {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let sb = Self(root);
        sb.put(".flea-test-sandbox", "claim cli r23 test\n");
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
            && name.is_some_and(|n| n.starts_with("flea-test-claim-r23-"))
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

fn padded_portal_conf(total_bytes: usize) -> String {
    let head = "[preferred]\norg.freedesktop.impl.portal.FileChooser=folio;gtk\n#";
    let pad = total_bytes.checked_sub(head.len() + 1).unwrap();
    format!("{head}{}\n", "x".repeat(pad))
}

fn packaged_service_with_exec_len(exec_len: usize) -> String {
    let head = "/usr/bin/true ";
    let exec = format!("{head}{}", "x".repeat(exec_len - head.len()));
    format!("[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec={exec}\n")
}

fn run_flea_cli(sb: &Sandbox, flea_bin: &Path, args: &[&str], config_home: &Path) -> Output {
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    Command::new(flea_bin)
        .args(args)
        .env_clear()
        .envs([
            ("PATH", format!("{}:{inherited}", sb.path("bin").display())),
            ("DBUS_SESSION_BUS_ADDRESS", bus),
            ("XDG_CURRENT_DESKTOP", "Test".to_string()),
            ("LC_ALL", "C.UTF-8".to_string()),
        ])
        .envs([
            ("HOME", sb.path("home")),
            ("TMPDIR", sb.path("tmp")),
            ("XDG_CONFIG_HOME", config_home.to_path_buf()),
            ("XDG_CONFIG_DIRS", sb.path("sysconfig")),
            ("XDG_DATA_HOME", sb.path("data")),
            ("XDG_DATA_DIRS", sb.path("sysdata")),
            ("XDG_STATE_HOME", sb.path("state")),
            ("XDG_RUNTIME_DIR", sb.path("run")),
            ("OMARCHY_PATH", sb.path("missing")),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap()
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

fn run_isolated_case(case: &str) {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new(case);
    let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    let bus = format!("unix:path={}/no-bus", sb.path("run").display());
    let mut state_home = sb.path("state");
    let mut desktop = "Test".to_string();
    let mut config_dirs = sb.path("sysconfig").into_os_string();
    match case {
        "padded_state_dock_copy_new" => {
            write_0600(&sb.path("config/mimeapps.list"), RIVAL_MIMEAPPS);
            sb.script("omarchy-dock", "if [ \"$1\" = pinned ] && [ \"$#\" -eq 1 ]; then printf 'folio\\n'; exit 0; fi\nexit 0");
            sb.script("systemctl", "exit 0");
            state_home = padded_dir(&sb.0, "state", PADDED_STATE_DOCK_LEN);
        }
        "massive_desktop_root_product_off" => {
            sb.put(PORTAL_PATH, PORTAL_BODY);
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
            ("XDG_STATE_HOME", state_home.into_os_string()),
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

#[test]
fn isolated_real_cli_completed_r23() {
    let Ok(case) = std::env::var("CLAIM_CLI_CASE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("CLAIM_CLI_ROOT").unwrap());
    let flea_bin = PathBuf::from(std::env::var_os("CLAIM_CLI_FLEA_BIN").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    match case.as_str() {
        "padded_state_dock_copy_new" => {
            let (done, elapsed) = run_completed(&flea_bin, false);
            assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert!(note.len() < 512, "len={}", note.len());
            assert!(note.contains("dock: could not save undo record"), "{note}");
            assert!(
                note.contains("File name too long") || note.contains("os error 36"),
                "{note}"
            );
        }
        "massive_desktop_root_product_off" => {
            let (done, elapsed) = run_completed(&flea_bin, true);
            assert!(elapsed < Duration::from_secs(13), "{elapsed:?}");
            let note = expect_error(&case, &done);
            assert_ne!(note, "flea --default off timed out");
            assert!(note.contains("timed out"), "{note}");
            let mimeapps = root.join("config/mimeapps.list");
            assert_eq!(fs::read_to_string(&mimeapps).unwrap(), FLEA_MIMEAPPS);
            assert_eq!(mode_of(&mimeapps), 0o600);
            assert!(!root.join("config/xdg-desktop-portal/portals.conf").exists());
            let bindings = fs::read_to_string(root.join("config/hypr/bindings.lua")).unwrap();
            assert!(!bindings.contains("-- flea --default: begin"), "{bindings}");
            assert!(!bindings.contains("-- flea --picker: begin"), "{bindings}");
        }
        other => panic!("unknown case: {other}"),
    }
}

#[test]
fn portal_and_service_1_mib_guards_roundtrip_exact_and_refuse_oversized() {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("1mib-guards");
    sb.put(PORTAL_PATH, PORTAL_BODY);
    sb.script("systemctl", "exit 0");
    sb.script("busctl", "exit 0");
    let cfg = sb.path("config");
    let exact_portal = padded_portal_conf(1_048_510);
    let over_portal = padded_portal_conf(1_048_511);

    for name in ["portals.conf", "test-portals.conf"] {
        let p = sb.path(&format!("config/xdg-desktop-portal/{name}"));
        write_0600(&p, &exact_portal);
        let claim = run_flea_cli(&sb, &flea_bin, &["--picker"], &cfg);
        assert!(claim.status.success(), "{name} exact claim: {claim:?}");
        assert_eq!(fs::metadata(&p).unwrap().len() as usize, ONE_MIB);
        assert_eq!(mode_of(&p), 0o600);
        let off = run_flea_cli(&sb, &flea_bin, &["--picker", "off"], &cfg);
        assert!(off.status.success(), "{name} exact off: {off:?}");
        assert_eq!(fs::read_to_string(&p).unwrap(), exact_portal);
        assert_eq!(mode_of(&p), 0o600);

        write_0600(&p, &over_portal);
        let refused = run_flea_cli(&sb, &flea_bin, &["--picker"], &cfg);
        assert!(!refused.status.success(), "{name} over must refuse");
        let err = String::from_utf8_lossy(&refused.stderr);
        assert!(err.contains("1 MiB") && err.contains("1048576"), "{err}");
        assert_eq!(fs::read_to_string(&p).unwrap(), over_portal);
        assert_eq!(mode_of(&p), 0o600);
        fs::remove_file(&p).unwrap();
    }

    sb.script("xdg-mime", "printf 'com.thisisgm.flea.desktop\\n'; exit 0");
    let user_svc = sb.path(USER_SVC_REL);
    sb.put(PACKAGED_SVC_REL, packaged_service_with_exec_len(1_048_456));
    let claim = run_flea_cli(&sb, &flea_bin, &["--default", "--no-udiskie"], &cfg);
    assert!(claim.status.success(), "svc exact claim: {claim:?}");
    assert_eq!(fs::metadata(&user_svc).unwrap().len() as usize, ONE_MIB);
    let off = run_flea_cli(&sb, &flea_bin, &["--default", "off", "--no-udiskie"], &cfg);
    assert!(off.status.success(), "svc exact off: {off:?}");
    assert!(!user_svc.exists());

    sb.put(PACKAGED_SVC_REL, packaged_service_with_exec_len(1_048_457));
    let create_ref = run_flea_cli(&sb, &flea_bin, &["--default", "--no-udiskie"], &cfg);
    assert!(!create_ref.status.success(), "svc over create must refuse");
    let err = String::from_utf8_lossy(&create_ref.stderr);
    assert!(err.contains("1 MiB") && err.contains("1048576"), "{err}");
    assert!(!user_svc.exists());

    let prior = format!(
        "{SERVICE_MARK}\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=/usr/bin/true\n"
    );
    fs::create_dir_all(user_svc.parent().unwrap()).unwrap();
    write_0600(&user_svc, &prior);
    let rewrite_ref = run_flea_cli(&sb, &flea_bin, &["--default", "--no-udiskie"], &cfg);
    assert!(
        !rewrite_ref.status.success(),
        "svc over rewrite must refuse"
    );
    let err = String::from_utf8_lossy(&rewrite_ref.stderr);
    assert!(err.contains("1 MiB") && err.contains("1048576"), "{err}");
    assert_eq!(fs::read_to_string(&user_svc).unwrap(), prior);
    assert_eq!(mode_of(&user_svc), 0o600);
}

#[test]
fn padded_state_home_dock_copy_new_preserves_enametoolong_cause() {
    run_isolated_case("padded_state_dock_copy_new");
}

#[test]
fn padded_config_home_udiskie_dir_preserves_read_and_type_cause() {
    let flea_bin = crate::cargo_artifacts::binary("flea");
    assert!(flea_bin.is_file(), "missing {}", flea_bin.display());
    let sb = Sandbox::new("padded-udiskie-dir");
    sb.script("xdg-mime", "printf 'rival.desktop\\n'; exit 0");
    fs::create_dir_all(sb.path("config/udiskie/config.yml")).unwrap();
    let cfg = padded_dir(&sb.0, "config", PADDED_CONFIG_UDISKIE_LEN);

    for args in [&["--udiskie", "off"][..], &["--default", "off"][..]] {
        let out = run_flea_cli(&sb, &flea_bin, args, &cfg);
        assert!(!out.status.success(), "{args:?} must refuse");
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr
            .lines()
            .find_map(|s| s.strip_prefix("flea: "))
            .expect("flea refusal line");
        assert!(first.len() < 512, "{args:?} len={}", first.len());
        assert!(first.contains("could not be read"), "{args:?}: {first}");
        assert!(first.contains("not a regular file"), "{args:?}: {first}");
    }
}

#[test]
fn massive_desktop_root_product_off_times_out_cleanly_and_finishes_removals() {
    run_isolated_case("massive_desktop_root_product_off");
}
