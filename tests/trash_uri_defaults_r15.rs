// Issue 1130 R15: sole-installed-handler release vs explicit and unreadable external overrides.
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R15_LOCK: Mutex<()> = Mutex::new(());
const MIMEAPPS_MAX: usize = 1024 * 1024;

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str, with_folio_dir: bool) -> Self {
        let _lock = REAL_MIME_R15_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r15-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin", "home", "config/hypr", "sysconfig",
            "data/applications", "sysdata/applications", "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r15 test\n").unwrap();
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nType=Application\nName=Flea\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        ).unwrap();
        if with_folio_dir {
            fs::write(
                root.join("sysdata/applications/folio.desktop"),
                "[Desktop Entry]\nType=Application\nName=Folio\nExec=/usr/bin/true %u\nMimeType=inode/directory;\n",
            ).unwrap();
            fs::write(
                root.join("sysdata/applications/mimeapps.list"),
                "[Default Applications]\ninode/directory=folio.desktop\n",
            ).unwrap();
        }
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        ).unwrap();
        flea::executable_file::write(&root.join("bin/hyprctl"), b"#!/bin/sh\nexit 1\n", 0o700).unwrap();
        Self { root, _lock }
    }

    fn path(&self, rel: &str) -> PathBuf { self.root.join(rel) }

    fn xdg_cmd(
        &self,
        program: &str,
        args: &[&str],
        desktop: &str,
        config_dirs: Option<&Path>,
        menu_prefix: &str,
    ) -> Command {
        let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_CONFIG_DIRS", config_dirs.unwrap_or(&self.path("sysconfig")))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", format!("{}:{inherited}", self.path("bin").display()))
            .env("LC_ALL", "C");
        if !desktop.is_empty() { cmd.env("XDG_CURRENT_DESKTOP", desktop); }
        if !menu_prefix.is_empty() { cmd.env("XDG_MENU_PREFIX", menu_prefix); }
        cmd
    }

    fn run_flea(&self, args: &[&str], desktop: &str, config_dirs: Option<&Path>, menu_prefix: &str) -> Output {
        self.xdg_cmd(env!("CARGO_BIN_EXE_flea"), args, desktop, config_dirs, menu_prefix).output().unwrap()
    }

    fn query_default(&self, mime: &str, desktop: &str, config_dirs: Option<&Path>, menu_prefix: &str) -> String {
        let out = self.xdg_cmd("xdg-mime", &["query", "default", mime], desktop, config_dirs, menu_prefix).output().unwrap();
        assert!(out.status.success(), "xdg-mime query failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Drop for XdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flea-test-mime-r15-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn comment_line_64() -> String { format!("#{}\n", "x".repeat(62)) }

#[test]
fn sole_installed_handler_release_succeeds_for_trash_only_and_both_mimes() {
    // Case A: Flea is sole installed desktop handler for x-scheme-handler/trash; Folio handles inode/directory.
    let sb = XdgSandbox::new("sole-trash", true);
    assert_eq!(sb.query_default("inode/directory", "", None, ""), "folio.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", "", None, ""), "com.thisisgm.flea.desktop");

    let off_absent = sb.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let out_abs = String::from_utf8_lossy(&off_absent.stdout);
    let err_abs = String::from_utf8_lossy(&off_absent.stderr);
    assert!(off_absent.status.success(), "absent off failed: stdout={out_abs} stderr={err_abs}");
    assert!(
        out_abs.contains("x-scheme-handler/trash: nothing to undo,")
            && out_abs.contains("does not exist (xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default)")
            && !out_abs.contains("only installed"),
        "{out_abs}"
    );
    assert!(!err_abs.contains("another configuration file") && err_abs.is_empty(), "{err_abs}");

    let claim = sb.run_flea(&["--default", "--no-udiskie"], "", None, "");
    assert!(claim.status.success(), "claim failed: {}", String::from_utf8_lossy(&claim.stderr));
    let mimeapps = sb.path("config/mimeapps.list");
    assert!(fs::read_to_string(&mimeapps).unwrap().contains("inode/directory=com.thisisgm.flea.desktop"));

    let off1 = sb.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let out1 = String::from_utf8_lossy(&off1.stdout);
    let err1 = String::from_utf8_lossy(&off1.stderr);
    assert!(off1.status.success(), "first off failed: stdout={out1} stderr={err1}");
    assert!(!fs::read_to_string(&mimeapps).unwrap().contains("com.thisisgm.flea.desktop"));
    assert!(out1.contains("inode/directory: now folio.desktop, Flea's line removed from"), "{out1}");
    assert!(
        out1.contains("x-scheme-handler/trash: nothing to undo,")
            && out1.contains("does not name com.thisisgm.flea.desktop (xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default)")
            && !out1.contains("only installed"),
        "{out1}"
    );
    assert!(!err1.contains("another configuration file") && err1.is_empty(), "{err1}");

    // Also prove direct removal of an explicit trash line when Flea is now sole handler, plus repeat off.
    fs::write(
        &mimeapps,
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    ).unwrap();
    let off_rm = sb.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let out_rm = String::from_utf8_lossy(&off_rm.stdout);
    let err_rm = String::from_utf8_lossy(&off_rm.stderr);
    assert!(off_rm.status.success(), "seeded off failed: stdout={out_rm} stderr={err_rm}");
    assert!(!fs::read_to_string(&mimeapps).unwrap().contains("com.thisisgm.flea.desktop"));
    assert!(
        out_rm.contains("x-scheme-handler/trash: Flea's entry removed from ")
            && out_rm.contains("; xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default")
            && !out_rm.contains("only installed")
            && !out_rm.contains("no explicit default remains"),
        "{out_rm}"
    );
    assert!(!err_rm.contains("another configuration file") && err_rm.is_empty(), "{err_rm}");
    assert_eq!(sb.query_default("inode/directory", "", None, ""), "folio.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", "", None, ""), "com.thisisgm.flea.desktop");

    let off2 = sb.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let out2 = String::from_utf8_lossy(&off2.stdout);
    let err2 = String::from_utf8_lossy(&off2.stderr);
    assert!(off2.status.success(), "repeat off failed: stdout={out2} stderr={err2}");
    assert!(out2.contains("with no explicit Flea default") && !out2.contains("only installed"), "{out2}");
    assert!(!err2.contains("another configuration file") && err2.is_empty(), "{err2}");
    drop(sb);

    // Case B: Flea is sole installed handler for BOTH inode/directory and x-scheme-handler/trash.
    let sb_both = XdgSandbox::new("sole-both", false);
    assert_eq!(sb_both.query_default("inode/directory", "", None, ""), "com.thisisgm.flea.desktop");
    assert_eq!(sb_both.query_default("x-scheme-handler/trash", "", None, ""), "com.thisisgm.flea.desktop");
    assert!(sb_both.run_flea(&["--default", "--no-udiskie"], "", None, "").status.success());

    let both_mimeapps = sb_both.path("config/mimeapps.list");
    fs::write(
        &both_mimeapps,
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    ).unwrap();
    let both_off1 = sb_both.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let both_out1 = String::from_utf8_lossy(&both_off1.stdout);
    let both_err1 = String::from_utf8_lossy(&both_off1.stderr);
    assert!(both_off1.status.success(), "sole-both first off failed: stdout={both_out1} stderr={both_err1}");
    assert!(!fs::read_to_string(&both_mimeapps).unwrap().contains("com.thisisgm.flea.desktop"));
    assert!(both_out1.contains("inode/directory: Flea's entry removed from ") && both_out1.contains("; xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default"), "{both_out1}");
    assert!(both_out1.contains("x-scheme-handler/trash: Flea's entry removed from "), "{both_out1}");
    assert!(!both_out1.contains("only installed") && !both_out1.contains("no explicit default remains"), "{both_out1}");
    assert!(!both_err1.contains("another configuration file") && both_err1.is_empty(), "{both_err1}");

    let both_off2 = sb_both.run_flea(&["--default", "off", "--no-udiskie"], "", None, "");
    let both_out2 = String::from_utf8_lossy(&both_off2.stdout);
    let both_err2 = String::from_utf8_lossy(&both_off2.stderr);
    assert!(both_off2.status.success(), "sole-both repeat off failed: stdout={both_out2} stderr={both_err2}");
    assert!(both_out2.matches("with no explicit Flea default").count() >= 2 && !both_out2.contains("only installed"), "{both_out2}");
    assert!(!both_err2.contains("another configuration file") && both_err2.is_empty(), "{both_err2}");
}

#[test]
fn explicit_defaults_list_and_menu_prefix_overrides_refuse_naming_file() {
    for (tag, rel, prefix, body) in [
        (
            "data-defaults",
            "data/applications/defaults.list",
            "",
            "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        ),
        (
            "menu-prefix-defaults",
            "data/applications/gnome-defaults.list",
            "gnome-",
            "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        ),
        (
            "sysdata-headerless-defaults",
            "sysdata/applications/defaults.list",
            "",
            "x-scheme-handler/trash=com.thisisgm.flea.desktop\n",
        ),
    ] {
        let sb = XdgSandbox::new(tag, true);
        // Install a competing rival trash handler first in mimeinfo.cache so fallback never masks the override.
        fs::write(
            sb.path("sysdata/applications/rival.desktop"),
            "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nMimeType=x-scheme-handler/trash;\n",
        ).unwrap();
        fs::write(
            sb.path("sysdata/applications/mimeinfo.cache"),
            "[MIME Cache]\nx-scheme-handler/trash=rival.desktop;com.thisisgm.flea.desktop;\n",
        ).unwrap();
        assert_eq!(
            sb.query_default("x-scheme-handler/trash", "", None, prefix),
            "rival.desktop",
            "{tag}: control must resolve to rival before override"
        );
        let override_path = sb.path(rel);
        fs::write(&override_path, body).unwrap();
        assert_eq!(
            sb.query_default("x-scheme-handler/trash", "", None, prefix),
            "com.thisisgm.flea.desktop",
            "{tag}"
        );
        let off = sb.run_flea(&["--default", "off", "--no-udiskie"], "", None, prefix);
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert_eq!(off.status.code(), Some(1), "{tag}: must refuse: {stderr}");
        assert!(stderr.contains(&override_path.display().to_string()), "{tag}: {stderr}");
        assert!(stderr.contains("defines it and takes precedence"), "{tag}: {stderr}");
    }
}

#[test]
fn unreadable_oversized_and_dangling_overrides_fail_closed_naming_file() {
    let huge = format!(
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n{}",
        comment_line_64().repeat(16_384)
    );
    assert!(huge.len() > MIMEAPPS_MAX);

    for (tag, rel, desktop, mode) in [
        ("huge-hypr", "config/hyprland-mimeapps.list", "Hyprland", "huge"),
        ("chmod0-hypr", "config/hyprland-mimeapps.list", "Hyprland", "chmod0"),
        ("dangling-hypr", "config/hyprland-mimeapps.list", "Hyprland", "dangling"),
        ("huge-defaults", "data/applications/defaults.list", "", "huge"),
        ("chmod0-defaults", "data/applications/defaults.list", "", "chmod0"),
        ("dangling-defaults", "data/applications/defaults.list", "", "dangling"),
    ] {
        let sb = XdgSandbox::new(tag, true);
        let bad_path = sb.path(rel);
        match mode {
            "huge" => fs::write(&bad_path, &huge).unwrap(),
            "chmod0" => {
                fs::write(&bad_path, "[Default Applications]\ntext/plain=other.desktop\n").unwrap();
                fs::set_permissions(&bad_path, fs::Permissions::from_mode(0o000)).unwrap();
            }
            "dangling" => symlink(Path::new("../missing/override.list"), &bad_path).unwrap(),
            _ => unreachable!(),
        }
        let off = sb.run_flea(&["--default", "off", "--no-udiskie"], desktop, None, "");
        let stderr = String::from_utf8_lossy(&off.stderr);
        if mode == "chmod0" {
            let _ = fs::set_permissions(&bad_path, fs::Permissions::from_mode(0o600));
        }
        assert_eq!(off.status.code(), Some(1), "{tag}: must fail closed: {stderr}");
        assert!(stderr.contains(&bad_path.display().to_string()), "{tag}: {stderr}");
        assert!(stderr.contains("could not be verified"), "{tag}: {stderr}");
    }
}

#[test]
fn xdg_config_dirs_matching_config_home_is_not_false_positive() {
    for kind in ["exact", "dot", "symlink"] {
        let sb = XdgSandbox::new(&format!("cfgdirs-{kind}"), true);
        let config_dirs = match kind {
            "exact" => sb.path("config"),
            "dot" => sb.path("config/."),
            "symlink" => {
                let alias = sb.path("config-alias");
                symlink(sb.path("config"), &alias).unwrap();
                alias
            }
            _ => unreachable!(),
        };
        let claim = sb.run_flea(&["--default", "--no-udiskie"], "", Some(&config_dirs), "");
        assert!(claim.status.success(), "{kind}: claim failed: {}", String::from_utf8_lossy(&claim.stderr));
        let mimeapps = sb.path("config/mimeapps.list");
        fs::write(
            &mimeapps,
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=other.desktop\n",
        ).unwrap();

        for attempt in ["first", "repeat"] {
            let off = sb.run_flea(&["--default", "off", "--no-udiskie"], "", Some(&config_dirs), "");
            let stdout = String::from_utf8_lossy(&off.stdout);
            let stderr = String::from_utf8_lossy(&off.stderr);
            assert!(off.status.success(), "{kind} {attempt}: off failed: stdout={stdout} stderr={stderr}");
            let body = fs::read_to_string(&mimeapps).unwrap();
            assert!(!body.contains("com.thisisgm.flea.desktop"), "{kind} {attempt}: {body}");
            assert!(body.contains("text/plain=other.desktop"), "{kind} {attempt}: {body}");
            assert!(stdout.contains("with no explicit Flea default") && !stdout.contains("only installed"), "{kind} {attempt}: {stdout}");
            assert!(stderr.is_empty(), "{kind} {attempt}: unexpected stderr: {stderr}");
        }
    }
}
