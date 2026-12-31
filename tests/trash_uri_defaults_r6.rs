// Issue 1130 R6: single-key exit-0 replacement conflict, equal-bytes new-inode mode guard, and repeated MIME keys.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R6_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R6_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r6-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r6 test\n").unwrap();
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r6-"))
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
fn exit_zero_single_key_replacement_preserves_editor_file_for_both_variants() {
    let real = real_xdg_mime();
    let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";

    for (tag, replacement, missing_key) in [
        (
            "exit0-dir-only",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
            "x-scheme-handler/trash",
        ),
        (
            "exit0-trash-only",
            "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
            "inode/directory",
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
        fs::write(
            sb.path("config/hyprland-mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
        )
        .unwrap();
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  exit 0\nfi\nexec '{real}' \"$@\"\n",
                src = repl_src.display(),
                tmp = editor_tmp.display(),
                ino = ino_log.display(),
                target = target.display(),
            ),
        );
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: incomplete exit-0 replacement must refuse: stdout={} stderr={stderr}",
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
            stderr.contains(missing_key) && stderr.contains("left untouched"),
            "{tag}: stderr must report missing key {missing_key} conflict: {stderr}"
        );
    }
}

#[test]
fn failed_first_setter_equal_bytes_new_inode_preserves_0600_and_reports_conflict() {
    let real = real_xdg_mime();
    let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";

    // (a) First setter copies unchanged 0644 bytes to a 0600 sibling, renames over target, and exits 4 without writing.
    let sb = XdgSandbox::new("first-fail-equal-bytes");
    let target = sb.path("config/mimeapps.list");
    let editor_tmp = sb.path("config/mimeapps.list.editor");
    let ino_log = sb.path("editor.ino");
    fs::write(&target, seed).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    write_script(
        &sb.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ]; then\n  cp '{target}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  exit 4\nfi\nexec '{real}' \"$@\"\n",
            target = target.display(),
            tmp = editor_tmp.display(),
            ino = ino_log.display(),
        ),
    );
    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(4), "stderr={stderr}");
    let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
    let meta = fs::metadata(&target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), seed);
    assert_eq!(meta.ino(), expected_ino, "replacement inode must stay untouched");
    assert_eq!(
        meta.permissions().mode() & 0o777,
        0o600,
        "replacement mode 0600 must NOT be widened to 0644"
    );
    assert!(
        stderr.contains("replaced concurrently") && stderr.contains("left untouched"),
        "stderr must report concurrent replacement conflict: {stderr}"
    );
    drop(sb);

    // (b1) Positive control: genuine first-setter write onto a 0600 file followed by second-setter exit 4 restores 0600.
    let sb_ctrl = XdgSandbox::new("genuine-write-0600");
    let ctrl_target = sb_ctrl.path("config/mimeapps.list");
    fs::write(&ctrl_target, seed).unwrap();
    fs::set_permissions(&ctrl_target, fs::Permissions::from_mode(0o600)).unwrap();
    write_script(
        &sb_ctrl.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then exit 4; fi\nexec '{real}' \"$@\"\n"
        ),
    );
    let ctrl_out = sb_ctrl.run_flea_umask_022(&["--default", "--no-udiskie"], "");
    assert_eq!(ctrl_out.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&ctrl_target).unwrap(), seed);
    assert_eq!(
        fs::metadata(&ctrl_target).unwrap().permissions().mode() & 0o777,
        0o600,
        "genuine setter write rollback must restore original 0600 mode"
    );
    drop(sb_ctrl);

    // (b2) Positive control: genuine equal-bytes setter write (pre-existing Flea behind override) on 0600 restores 0600.
    let sb_eq = XdgSandbox::new("genuine-equal-bytes-0600");
    let eq_target = sb_eq.path("config/mimeapps.list");
    let eq_seed = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    fs::write(&eq_target, eq_seed).unwrap();
    fs::set_permissions(&eq_target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(
        sb_eq.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\ninode/directory=backup.desktop\n",
    )
    .unwrap();
    write_script(
        &sb_eq.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then exit 4; fi\nexec '{real}' \"$@\"\n"
        ),
    );
    let eq_out = sb_eq.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
    assert_eq!(eq_out.status.code(), Some(4));
    assert_eq!(fs::read_to_string(&eq_target).unwrap(), eq_seed);
    assert_eq!(
        fs::metadata(&eq_target).unwrap().permissions().mode() & 0o777,
        0o600,
        "verified equal-bytes setter write rollback must restore original 0600 mode"
    );
}

#[test]
fn duplicate_claimed_mime_keys_refuse_without_modifying_file_or_defaults() {
    for (tag, seed, dup_key) in [
        (
            "dup-directory",
            "[Default Applications]\ninode/directory=chosen.desktop\ninode/directory=backup.desktop\nx-scheme-handler/trash=chosen.desktop\n",
            "inode/directory",
        ),
        (
            "dup-trash",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\nx-scheme-handler/trash=backup.desktop\n",
            "x-scheme-handler/trash",
        ),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        fs::write(&target, seed).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let before_meta = fs::metadata(&target).unwrap();
        assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop", "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop", "{tag}");

        let out = sb.run_flea(&["--default", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: repeated claimed key must refuse: stdout={} stderr={stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
        let after_meta = fs::metadata(&target).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), seed, "{tag}: bytes must stay intact");
        assert_eq!(after_meta.ino(), before_meta.ino(), "{tag}: inode must stay intact");
        assert_eq!(after_meta.permissions().mode() & 0o777, 0o600, "{tag}: mode must stay intact");
        assert_eq!(
            sb.query_default("inode/directory", ""),
            "chosen.desktop",
            "{tag}: effective inode/directory default must stay chosen.desktop"
        );
        assert_eq!(
            sb.query_default("x-scheme-handler/trash", ""),
            "chosen.desktop",
            "{tag}: effective x-scheme-handler/trash default must stay chosen.desktop"
        );
        assert!(
            stderr.contains(dup_key) && stderr.contains("more than once"),
            "{tag}: stderr must name duplicate key {dup_key}: {stderr}"
        );
    }
}
