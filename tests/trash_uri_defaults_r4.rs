// Issue 1130 R4: concurrent-edit-safe rollback, pre-return validation, and 0600 symlink mode preservation.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

static REAL_MIME_R4_LOCK: Mutex<()> = Mutex::new(());
const MIMEAPPS_MAX: usize = 1024 * 1024;

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R4_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r4-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin", "home", "config/hypr", "dotfiles", "sysconfig",
            "data/applications", "sysdata/applications", "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r4 test\n").unwrap();
        let entry = |name: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;text/plain;\n"
            )
        };
        for (rel, name) in [
            ("data/applications/com.thisisgm.flea.desktop", "Flea"),
            ("data/applications/chosen.desktop", "Chosen"),
            ("data/applications/backup.desktop", "Backup"),
            ("sysdata/applications/folio.desktop", "Folio"),
        ] {
            fs::write(root.join(rel), entry(name)).unwrap();
        }
        fs::write(
            root.join("sysdata/applications/mimeapps.list"),
            "[Default Applications]\ninode/directory=folio.desktop\nx-scheme-handler/trash=folio.desktop\n",
        )
        .unwrap();
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        )
        .unwrap();
        write_script(&root, "hyprctl", "exit 1\n");
        Self { root, _lock }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn xdg_cmd(&self, program: &str, args: &[&str], desktop: &str) -> Command {
        let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_CONFIG_DIRS", self.path("sysconfig"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", format!("{}:{inherited}", self.path("bin").display()))
            .env("LC_ALL", "C");
        if !desktop.is_empty() {
            cmd.env("XDG_CURRENT_DESKTOP", desktop);
        }
        cmd
    }

    fn run_flea(&self, args: &[&str], desktop: &str) -> Output {
        self.xdg_cmd(env!("CARGO_BIN_EXE_flea"), args, desktop).output().unwrap()
    }

    fn run_flea_umask_022(&self, args: &[&str], desktop: &str) -> Output {
        let mut sh_args = vec!["-c", "umask 022; exec \"$@\"", "sh", env!("CARGO_BIN_EXE_flea")];
        sh_args.extend_from_slice(args);
        self.xdg_cmd("/bin/sh", &sh_args, desktop).output().unwrap()
    }

    fn run_real_xdg_mime(&self, args: &[&str], desktop: &str) {
        let out = self.xdg_cmd(&real_xdg_mime(), args, desktop).output().unwrap();
        assert!(out.status.success(), "real xdg-mime {:?} failed: {}", args, String::from_utf8_lossy(&out.stderr));
    }

    fn query_default(&self, mime: &str, desktop: &str) -> String {
        let out = self.xdg_cmd(&real_xdg_mime(), &["query", "default", mime], desktop).output().unwrap();
        assert!(out.status.success(), "xdg-mime query failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Drop for XdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flea-test-mime-r4-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn write_script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

fn real_xdg_mime() -> String {
    let out = Command::new("sh").args(["-c", "command -v xdg-mime"]).output().unwrap();
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!path.is_empty(), "real xdg-mime must be installed");
    path
}

fn comment_line_64() -> String {
    format!("#{}\n", "x".repeat(62))
}

#[test]
fn concurrent_write_during_failed_claim_is_preserved_for_absent_and_present_files() {
    let real = real_xdg_mime();
    let install_concurrent_writer = |sb: &XdgSandbox| {
        let live_config = sb.path("config");
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  XDG_CONFIG_HOME='{live}' '{real}' default backup.desktop text/plain || exit 9\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
                live = live_config.display(),
            ),
        );
    };

    // Case A: initially absent mimeapps.list must NOT be unlinked when another app writes text/plain.
    let sb_abs = XdgSandbox::new("concurrent-absent");
    install_concurrent_writer(&sb_abs);
    let out_abs = sb_abs.run_flea(&["--default", "--no-udiskie"], "");
    assert_eq!(out_abs.status.code(), Some(4));
    assert!(sb_abs.path("config/mimeapps.list").is_file(), "concurrently written mimeapps.list must not be unlinked");
    assert_eq!(sb_abs.query_default("text/plain", ""), "backup.desktop");
    assert_eq!(sb_abs.query_default("inode/directory", ""), "folio.desktop");
    assert_eq!(sb_abs.query_default("x-scheme-handler/trash", ""), "folio.desktop");
    drop(sb_abs);

    // Case B: initially present mimeapps.list keeps concurrent text/plain AND restores directory + trash.
    let sb_pres = XdgSandbox::new("concurrent-present");
    fs::write(
        sb_pres.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n",
    )
    .unwrap();
    install_concurrent_writer(&sb_pres);
    let out_pres = sb_pres.run_flea(&["--default", "--no-udiskie"], "");
    assert_eq!(out_pres.status.code(), Some(4));
    assert_eq!(sb_pres.query_default("text/plain", ""), "backup.desktop");
    assert_eq!(sb_pres.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_pres.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
}

#[test]
fn concurrent_editor_replacement_during_failed_claim_is_preserved_intact() {
    let real = real_xdg_mime();
    let replacement = "[Default Applications]\ntext/plain=backup.desktop\n";
    let install_editor_replace = |sb: &XdgSandbox| {
        let target = sb.path("config/mimeapps.list");
        let tmp = sb.path("config/mimeapps.list.editor");
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  printf '[Default Applications]\\ntext/plain=backup.desktop\\n' > '{tmp}'\n  mv '{tmp}' '{target}'\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
                tmp = tmp.display(),
                target = target.display()
            ),
        );
    };

    // Case A: initially absent mimeapps.list replaced by editor with only text/plain.
    let sb_abs = XdgSandbox::new("editor-replace-absent");
    install_editor_replace(&sb_abs);
    let out_abs = sb_abs.run_flea(&["--default", "--no-udiskie"], "");
    assert_eq!(out_abs.status.code(), Some(4));
    assert_eq!(fs::read_to_string(sb_abs.path("config/mimeapps.list")).unwrap(), replacement);
    assert_eq!(sb_abs.query_default("text/plain", ""), "backup.desktop");
    drop(sb_abs);

    // Case B: initially present mimeapps.list replaced by editor with only text/plain.
    let sb_pres = XdgSandbox::new("editor-replace-present");
    fs::write(
        sb_pres.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n",
    )
    .unwrap();
    install_editor_replace(&sb_pres);
    let out_pres = sb_pres.run_flea(&["--default", "--no-udiskie"], "");
    assert_eq!(out_pres.status.code(), Some(4));
    assert_eq!(fs::read_to_string(sb_pres.path("config/mimeapps.list")).unwrap(), replacement);
    assert_eq!(sb_pres.query_default("text/plain", ""), "backup.desktop");
}

#[test]
fn already_flea_validates_oversized_and_dangling_mimeapps_before_returning() {
    // Case A: pre-existing > 1 MiB (1,048,627-byte) mimeapps.list where both queries already return Flea.
    let sb_big = XdgSandbox::new("already-oversize");
    let seed = comment_line_64().repeat(16_383);
    assert_eq!(seed.len(), 1_048_512);
    fs::write(sb_big.path("config/mimeapps.list"), &seed).unwrap();
    sb_big.run_real_xdg_mime(&["default", "com.thisisgm.flea.desktop", "inode/directory"], "");
    sb_big.run_real_xdg_mime(&["default", "com.thisisgm.flea.desktop", "x-scheme-handler/trash"], "");
    let before_bytes = fs::read(sb_big.path("config/mimeapps.list")).unwrap();
    assert!(before_bytes.len() > MIMEAPPS_MAX, "len={}", before_bytes.len());
    assert_eq!(sb_big.query_default("inode/directory", ""), "com.thisisgm.flea.desktop");
    assert_eq!(sb_big.query_default("x-scheme-handler/trash", ""), "com.thisisgm.flea.desktop");
    let out_big = sb_big.run_flea(&["--default", "--no-udiskie"], "");
    assert!(
        !out_big.status.success(),
        "already-Flea claim on > 1 MiB mimeapps.list must refuse: stdout={} stderr={}",
        String::from_utf8_lossy(&out_big.stdout),
        String::from_utf8_lossy(&out_big.stderr)
    );
    assert_eq!(fs::read(sb_big.path("config/mimeapps.list")).unwrap(), before_bytes);
    drop(sb_big);

    // Case B: dangling mimeapps.list while hyprland-mimeapps.list resolves both keys to Flea.
    let sb_dang = XdgSandbox::new("already-dangling");
    let target = PathBuf::from("../missing.list");
    let link = sb_dang.path("config/mimeapps.list");
    symlink(&target, &link).unwrap();
    fs::write(
        sb_dang.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    )
    .unwrap();
    assert_eq!(sb_dang.query_default("inode/directory", "Hyprland"), "com.thisisgm.flea.desktop");
    assert_eq!(sb_dang.query_default("x-scheme-handler/trash", "Hyprland"), "com.thisisgm.flea.desktop");
    let out_dang = sb_dang.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert!(
        !out_dang.status.success(),
        "already-Flea claim on dangling mimeapps.list must refuse: stdout={} stderr={}",
        String::from_utf8_lossy(&out_dang.stdout),
        String::from_utf8_lossy(&out_dang.stderr)
    );
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), target);
    drop(sb_dang);

    // Case C: valid repeat claim leaves a normal mimeapps.list completely untouched.
    let sb_ok = XdgSandbox::new("already-valid");
    let normal = sb_ok.path("config/mimeapps.list");
    let content = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";
    fs::write(&normal, content).unwrap();
    let held = fs::File::open(&normal).unwrap();
    held.set_modified(UNIX_EPOCH + Duration::from_secs(1_000_000_000)).unwrap();
    let before = held.metadata().unwrap();
    let out_ok = sb_ok.run_flea(&["--default", "--no-udiskie"], "");
    assert!(out_ok.status.success(), "valid repeat claim failed: {}", String::from_utf8_lossy(&out_ok.stderr));
    let stdout = String::from_utf8_lossy(&out_ok.stdout);
    assert!(stdout.contains("inode/directory: already com.thisisgm.flea.desktop"), "{stdout}");
    assert!(stdout.contains("x-scheme-handler/trash: already com.thisisgm.flea.desktop"), "{stdout}");
    let after = fs::metadata(&normal).unwrap();
    assert_eq!(fs::read_to_string(&normal).unwrap(), content);
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert_eq!(after.ino(), before.ino());
}

#[test]
fn working_symlink_target_mode_0600_survives_rollback_and_claim_off_under_umask_022() {
    let sb = XdgSandbox::new("mode-0600");
    let target_file = sb.path("dotfiles/handlers");
    let rel_target = PathBuf::from("../dotfiles/handlers");
    let link = sb.path("config/mimeapps.list");
    let comment = "# user comment\n";
    fs::write(&target_file, comment).unwrap();
    fs::set_permissions(&target_file, fs::Permissions::from_mode(0o600)).unwrap();
    symlink(&rel_target, &link).unwrap();

    // Case A: Hyprland Trash shadow triggers rollback; mode 0600, symlink, and bytes survive.
    let hypr = sb.path("config/hyprland-mimeapps.list");
    fs::write(&hypr, "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n").unwrap();
    let failed = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
    assert!(!failed.status.success(), "shadowed claim must refuse");
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(fs::read_to_string(&target_file).unwrap(), comment);
    assert_eq!(fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o600, "rollback must restore 0600");

    // Case B: successful claim -> off with empty explicit lists keeps mode 0600 and symlink.
    fs::remove_file(&hypr).unwrap();
    let claim = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
    assert!(claim.status.success(), "claim failed: {}", String::from_utf8_lossy(&claim.stderr));
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o600, "claim must preserve 0600");

    let off = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
    assert!(off.status.success(), "off failed: {}", String::from_utf8_lossy(&off.stderr));
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o600, "off must preserve 0600");

    // Case C: successful claim -> off with explicit chosen.desktop lists also keeps mode 0600.
    let seeded = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    fs::write(&target_file, seeded).unwrap();
    fs::set_permissions(&target_file, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(sb.run_flea_umask_022(&["--default", "--no-udiskie"], "").status.success());
    assert_eq!(fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o600);
    assert!(sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "").status.success());
    assert_eq!(fs::metadata(&target_file).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
}
