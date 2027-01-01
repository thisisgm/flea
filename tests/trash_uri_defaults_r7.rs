// Issue 1130 R7: private staged MIME preparation and single version-checked publish.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R7_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R7_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r7-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r7 test\n").unwrap();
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r7-"))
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
fn indented_claimed_mime_keys_refuse_without_modifying_file_or_defaults() {
    for (tag, seed, bad_key, expect_dir, expect_trash) in [
        (
            "indent-trash",
            "[Default Applications]\ninode/directory=chosen.desktop\n x-scheme-handler/trash=chosen.desktop\n",
            "x-scheme-handler/trash",
            "chosen.desktop",
            "folio.desktop",
        ),
        (
            "indent-dir",
            "[Default Applications]\n inode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n",
            "inode/directory",
            "folio.desktop",
            "chosen.desktop",
        ),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        fs::write(&target, seed).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let before_meta = fs::metadata(&target).unwrap();
        assert_eq!(sb.query_default("inode/directory", ""), expect_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), expect_trash, "{tag}");

        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: indented claimed key must refuse: stdout={} stderr={stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
        let after_meta = fs::metadata(&target).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), seed, "{tag}: bytes must stay intact");
        assert_eq!(after_meta.ino(), before_meta.ino(), "{tag}: inode must stay intact");
        assert_eq!(
            after_meta.permissions().mode() & 0o777,
            0o600,
            "{tag}: mode 0600 must stay intact"
        );
        assert_eq!(sb.query_default("inode/directory", ""), expect_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), expect_trash, "{tag}");
        assert!(
            stderr.contains(bad_key),
            "{tag}: stderr must name indented key {bad_key}: {stderr}"
        );
    }
}

#[test]
fn partial_claim_repair_exit_zero_replacement_preserves_editor_file_for_both_variants() {
    let real = real_xdg_mime();
    for (tag, seed, setter_mime, replacement) in [
        (
            "repair-trash-replace",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=chosen.desktop\n",
            "x-scheme-handler/trash",
            "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
        ),
        (
            "repair-dir-replace",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
            "inode/directory",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
        ),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        let editor_tmp = sb.path("config/mimeapps.list.editor");
        let repl_src = sb.path("config/replacement.body");
        let ino_log = sb.path("editor.ino");
        fs::write(&target, seed).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        fs::write(&repl_src, replacement).unwrap();
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"{setter_mime}\" ]; then\n  '{real}' \"$@\" || exit 8\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  exit 0\nfi\nexec '{real}' \"$@\"\n",
                src = repl_src.display(),
                tmp = editor_tmp.display(),
                ino = ino_log.display(),
                target = target.display(),
            ),
        );
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: concurrent replacement during 1-key repair must refuse: stdout={} stderr={stderr}",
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
            "{tag}: editor replacement mode 0600 must stay untouched"
        );
        assert!(
            stderr.contains("concurrently") && stderr.contains("left untouched"),
            "{tag}: stderr must report concurrent replacement conflict: {stderr}"
        );
    }
}

#[test]
fn first_setter_exit_4_trailing_semicolon_new_inode_preserves_0600_editor_file() {
    let real = real_xdg_mime();
    let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    let edited = "[Default Applications]\ninode/directory=chosen.desktop;\nx-scheme-handler/trash=chosen.desktop\n";

    let sb = XdgSandbox::new("trailing-semicolon-exit4");
    let target = sb.path("config/mimeapps.list");
    let editor_tmp = sb.path("config/mimeapps.list.editor");
    let edited_src = sb.path("config/edited.body");
    let ino_log = sb.path("editor.ino");
    fs::write(&target, seed).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&edited_src, edited).unwrap();
    write_script(
        &sb.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ]; then\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
            src = edited_src.display(),
            tmp = editor_tmp.display(),
            ino = ino_log.display(),
            target = target.display(),
        ),
    );
    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
    assert_eq!(out.status.code(), Some(4), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
    let meta = fs::metadata(&target).unwrap();
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        edited,
        "trailing semicolon editor bytes must stay untouched"
    );
    assert_eq!(meta.ino(), expected_ino, "editor inode must stay untouched");
    assert_eq!(
        meta.permissions().mode() & 0o777,
        0o600,
        "editor mode 0600 must not be widened to 0644"
    );
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
}

#[test]
fn first_setter_real_equal_bytes_write_exit_4_preserves_0600_file() {
    let real = real_xdg_mime();
    let seed = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=chosen.desktop\n";

    let sb = XdgSandbox::new("first-equal-bytes-0600");
    let target = sb.path("config/mimeapps.list");
    fs::write(&target, seed).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    let before_meta = fs::metadata(&target).unwrap();
    fs::write(
        sb.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\ninode/directory=backup.desktop\n",
    )
    .unwrap();
    write_script(
        &sb.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ]; then\n  '{real}' \"$@\" || exit 8\n  exit 4\nfi\nexec '{real}' \"$@\"\n"
        ),
    );
    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
    assert_eq!(out.status.code(), Some(4), "stderr={}", String::from_utf8_lossy(&out.stderr));
    let after_meta = fs::metadata(&target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), seed, "live bytes must stay untouched");
    assert_eq!(
        after_meta.permissions().mode() & 0o777,
        0o600,
        "live mode 0600 must stay untouched"
    );
    assert_eq!(after_meta.ino(), before_meta.ino(), "live inode must stay untouched");
}
