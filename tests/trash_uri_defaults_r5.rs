// Issue 1130 R5: exact-stage rollback, pre-existing Flea preservation, post-setter verification, and tail edit survival.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R5_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R5_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r5-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin",
            "home",
            "config/hypr",
            "sysconfig",
            "data/applications",
            "sysdata/applications",
            "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r5 test\n").unwrap();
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
        self.xdg_cmd(env!("CARGO_BIN_EXE_flea"), args, desktop)
            .output()
            .unwrap()
    }

    fn run_flea_umask_022(&self, args: &[&str], desktop: &str) -> Output {
        let mut sh_args = vec![
            "-c",
            "umask 022; exec \"$@\"",
            "sh",
            env!("CARGO_BIN_EXE_flea"),
        ];
        sh_args.extend_from_slice(args);
        self.xdg_cmd("/bin/sh", &sh_args, desktop).output().unwrap()
    }

    fn query_default(&self, mime: &str, desktop: &str) -> String {
        let out = self
            .xdg_cmd(&real_xdg_mime(), &["query", "default", mime], desktop)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "xdg-mime query failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Drop for XdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self
                    .root
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("flea-test-mime-r5-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn write_script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

fn real_xdg_mime() -> String {
    let out = Command::new("sh")
        .args(["-c", "command -v xdg-mime"])
        .output()
        .unwrap();
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!path.is_empty(), "real xdg-mime must be installed");
    path
}

#[test]
fn rollback_preserves_preexisting_flea_trash_default_across_failed_setters() {
    let real = real_xdg_mime();

    // Case A: generic Trash is already Flea while Hyprland overrides Trash to backup.desktop;
    // second-setter wrapper writes text/plain=backup.desktop and exits 4 WITHOUT writing Trash.
    let sb_nowrite = XdgSandbox::new("preexisting-flea-nowrite");
    fs::write(
        sb_nowrite.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    )
    .unwrap();
    fs::write(
        sb_nowrite.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();
    let live_a = sb_nowrite.path("config");
    write_script(
        &sb_nowrite.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  XDG_CONFIG_HOME='{live}' '{real}' default backup.desktop text/plain || exit 9\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
            live = live_a.display(),
        ),
    );
    let out_a = sb_nowrite.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert_eq!(out_a.status.code(), Some(4));
    assert_eq!(
        sb_nowrite.query_default("x-scheme-handler/trash", ""),
        "com.thisisgm.flea.desktop",
        "pre-existing generic Trash=Flea must survive rollback"
    );
    assert_eq!(sb_nowrite.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_nowrite.query_default("text/plain", ""), "backup.desktop");
    drop(sb_nowrite);

    // Case B: generic Trash lists chosen.desktop;com.thisisgm.flea.desktop; and the failed setter
    // DOES write Trash before writing text/plain=backup.desktop and exiting 4.
    let sb_wrote = XdgSandbox::new("preexisting-flea-wrote");
    fs::write(
        sb_wrote.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop;com.thisisgm.flea.desktop;\n",
    )
    .unwrap();
    fs::write(
        sb_wrote.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();
    let live_b = sb_wrote.path("config");
    write_script(
        &sb_wrote.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  XDG_CONFIG_HOME='{live}' '{real}' default backup.desktop text/plain || exit 9\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
            live = live_b.display(),
        ),
    );
    let out_b = sb_wrote.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert_eq!(out_b.status.code(), Some(4));
    let body_b = fs::read_to_string(sb_wrote.path("config/mimeapps.list")).unwrap();
    assert!(
        body_b.contains("x-scheme-handler/trash=chosen.desktop;com.thisisgm.flea.desktop"),
        "exact prior ordered Trash list including pre-existing Flea must be restored: {body_b}"
    );
    assert_eq!(sb_wrote.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_wrote.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
    assert_eq!(sb_wrote.query_default("text/plain", ""), "backup.desktop");
    drop(sb_wrote);

    // Case C: generic Trash lists com.thisisgm.flea.desktop;chosen.desktop; and failed setter writes before exiting 4.
    let sb_lead = XdgSandbox::new("preexisting-flea-leading");
    fs::write(
        sb_lead.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\n",
    )
    .unwrap();
    fs::write(
        sb_lead.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();
    let live_c = sb_lead.path("config");
    write_script(
        &sb_lead.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  XDG_CONFIG_HOME='{live}' '{real}' default backup.desktop text/plain || exit 9\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
            live = live_c.display(),
        ),
    );
    let out_c = sb_lead.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert_eq!(out_c.status.code(), Some(4));
    let body_c = fs::read_to_string(sb_lead.path("config/mimeapps.list")).unwrap();
    assert!(
        body_c.contains("x-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop"),
        "exact prior ordered Trash list leading with Flea must be restored: {body_c}"
    );
    assert_eq!(
        sb_lead.query_default("x-scheme-handler/trash", ""),
        "com.thisisgm.flea.desktop"
    );
    assert_eq!(sb_lead.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_lead.query_default("text/plain", ""), "backup.desktop");
}

#[test]
fn exit_zero_setter_with_0600_editor_replacement_preserves_bytes_inode_mode_and_reports_conflict() {
    let real = real_xdg_mime();
    let replacement = "[Default Applications]\ntext/plain=backup.desktop\n";

    for (tag, prior_content) in [
        (
            "exit0-replace-explicit",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n",
        ),
        ("exit0-replace-comment", "# user comment\n"),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        let editor_tmp = sb.path("config/mimeapps.list.editor");
        let ino_log = sb.path("editor.ino");
        fs::write(&target, prior_content).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(
            sb.path("config/hyprland-mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
        )
        .unwrap();
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  printf '[Default Applications]\\ntext/plain=backup.desktop\\n' > '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  exit 0\nfi\nexec '{real}' \"$@\"\n",
                tmp = editor_tmp.display(),
                ino = ino_log.display(),
                target = target.display(),
            ),
        );
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: replacement file without our writes must refuse: stdout={} stderr={stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
        let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
        let meta = fs::metadata(&target).unwrap();
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            replacement,
            "{tag}: editor replacement bytes must stay untouched"
        );
        assert_eq!(meta.ino(), expected_ino, "{tag}: editor replacement inode must stay untouched");
        assert_eq!(
            meta.permissions().mode() & 0o777,
            0o600,
            "{tag}: editor replacement mode 0600 must not be overwritten with 0644"
        );
        assert!(
            stderr.contains("replaced or modified concurrently") && stderr.contains("left untouched"),
            "{tag}: stderr must report concurrent replacement conflict: {stderr}"
        );
    }
}

#[test]
fn rollback_preserves_concurrent_tail_reorder_and_deletion_during_readback() {
    let real = real_xdg_mime();
    let seed = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop\n";

    for (tag, mutated_line, expected_dir_line) in [
        (
            "tail-reorder",
            "inode/directory=com.thisisgm.flea.desktop;backup.desktop;chosen.desktop;",
            "inode/directory=backup.desktop;chosen.desktop",
        ),
        (
            "tail-delete",
            "inode/directory=com.thisisgm.flea.desktop;backup.desktop;",
            "inode/directory=backup.desktop",
        ),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        let armed = sb.path("armed");
        let fired = sb.path("fired");
        fs::write(&target, seed).unwrap();
        fs::write(
            sb.path("config/hyprland-mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
        )
        .unwrap();
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  : > '{armed}'\n  exit 0\nfi\nif [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ -f '{armed}' ]; then\n  rm -f '{armed}'\n  sed 's|^inode/directory=.*$|{mutated}|' '{target}' > '{target}.edit'\n  mv '{target}.edit' '{target}'\n  : > '{fired}'\nfi\nexec '{real}' \"$@\"\n",
                armed = armed.display(),
                fired = fired.display(),
                mutated = mutated_line,
                target = target.display(),
            ),
        );
        let out = sb.run_flea(&["--default", "--no-udiskie"], "Hyprland");
        assert!(
            !out.status.success(),
            "{tag}: shadowed claim must refuse: stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(fired.is_file(), "{tag}: concurrent readback edit hook must have fired");
        let final_body = fs::read_to_string(&target).unwrap();
        assert!(
            !final_body.contains("com.thisisgm.flea.desktop"),
            "{tag}: Flea must be stripped from rolled-back file: {final_body}"
        );
        assert_eq!(
            sb.query_default("inode/directory", ""),
            "backup.desktop",
            "{tag}: concurrent tail edit must survive rollback: {final_body}"
        );
        assert_eq!(
            sb.query_default("x-scheme-handler/trash", ""),
            "chosen.desktop",
            "{tag}: untouched Trash key must revert to chosen.desktop: {final_body}"
        );
        assert!(
            final_body.lines().any(|line| line == expected_dir_line),
            "{tag}: expected exact line {expected_dir_line:?} in:\n{final_body}"
        );
    }
}
