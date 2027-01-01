// Issue 1130 R10: CR-preserving raw skipped-key checks and strict claimed-token rollback validation.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R10_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R10_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r10-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r10 test\n").unwrap();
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r10-"))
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

fn run_swap_conflict_case(
    tag: &str,
    seed: Option<&str>,
    arm_on_mime: &str,
    hypr_override: Option<&str>,
    replacement: &str,
) -> (String, String, String) {
    let real = real_xdg_mime();
    let sb = XdgSandbox::new(tag);
    let target = sb.path("config/mimeapps.list");
    let editor_tmp = sb.path("config/mimeapps.list.editor");
    let repl_src = sb.path("config/replacement.body");
    let armed = sb.path("armed");
    let fired = sb.path("fired");
    let ino_log = sb.path("editor.ino");

    // Measure exact effective answers for the replacement body under real xdg-mime before seeding.
    fs::write(&target, replacement).unwrap();
    let expect_dir = sb.query_default("inode/directory", "");
    let expect_trash = sb.query_default("x-scheme-handler/trash", "");
    let expect_plain = sb.query_default("text/plain", "");
    assert_eq!(expect_plain, "backup.desktop", "{tag}");
    fs::remove_file(&target).unwrap();

    if let Some(seed_body) = seed {
        fs::write(&target, seed_body).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    }
    fs::write(&repl_src, replacement).unwrap();
    let desktop = if let Some(ov) = hypr_override {
        fs::write(sb.path("config/hyprland-mimeapps.list"), ov).unwrap();
        "Hyprland"
    } else {
        ""
    };
    write_script(
        &sb.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"{arm_on_mime}\" ]; then\n  '{real}' \"$@\" || exit 8\n  : > '{armed}'\n  exit 0\nfi\nif [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ -f '{armed}' ]; then\n  rm -f '{armed}'\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  : > '{fired}'\nfi\nexec '{real}' \"$@\"\n",
            armed = armed.display(),
            src = repl_src.display(),
            tmp = editor_tmp.display(),
            ino = ino_log.display(),
            target = target.display(),
            fired = fired.display(),
        ),
    );

    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], desktop);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "{tag}: claim must fail closed: stdout={} stderr={stderr}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(fired.is_file(), "{tag}: readback swap hook must have fired");
    assert!(
        stderr.contains("replaced or modified concurrently") && stderr.contains("left untouched"),
        "{tag}: stderr must report concurrent conflict: {stderr}"
    );
    let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
    let meta = fs::metadata(&target).unwrap();
    assert_eq!(
        fs::read(&target).unwrap(),
        replacement.as_bytes(),
        "{tag}: editor replacement bytes must stay untouched"
    );
    assert_eq!(meta.ino(), expected_ino, "{tag}: editor inode must stay untouched");
    assert_eq!(
        meta.permissions().mode() & 0o777,
        0o600,
        "{tag}: editor mode 0600 must stay untouched"
    );
    assert_eq!(sb.query_default("inode/directory", ""), expect_dir, "{tag}");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), expect_trash, "{tag}");
    assert_eq!(sb.query_default("text/plain", ""), expect_plain, "{tag}");
    (expect_dir, expect_trash, expect_plain)
}

#[test]
fn one_key_repair_crlf_skipped_key_preserves_editor_file() {
    let dir_seed = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n";
    let trash_seed = "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";
    let cases = [
        (
            "dir-skip-cr-only",
            dir_seed,
            "x-scheme-handler/trash",
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\r\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
        ),
        (
            "dir-skip-whole-crlf",
            dir_seed,
            "x-scheme-handler/trash",
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
            "[Default Applications]\r\ninode/directory=com.thisisgm.flea.desktop\r\nx-scheme-handler/trash=com.thisisgm.flea.desktop;\r\ntext/plain=backup.desktop;\r\n",
        ),
        (
            "trash-skip-cr-only",
            trash_seed,
            "inode/directory",
            "[Default Applications]\ninode/directory=backup.desktop\n",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\r\ntext/plain=backup.desktop\n",
        ),
        (
            "trash-skip-whole-crlf",
            trash_seed,
            "inode/directory",
            "[Default Applications]\ninode/directory=backup.desktop\n",
            "[Default Applications]\r\ninode/directory=com.thisisgm.flea.desktop;\r\nx-scheme-handler/trash=com.thisisgm.flea.desktop\r\ntext/plain=backup.desktop;\r\n",
        ),
    ];

    for (tag, seed, claimed_mime, hypr_override, replacement) in cases {
        let (dir_def, trash_def, _) = run_swap_conflict_case(
            tag,
            Some(seed),
            claimed_mime,
            Some(hypr_override),
            replacement,
        );
        if claimed_mime == "x-scheme-handler/trash" {
            assert_eq!(dir_def, "folio.desktop", "{tag}: CR on skipped directory must fall back");
            assert_eq!(trash_def, "com.thisisgm.flea.desktop", "{tag}");
        } else {
            assert_eq!(dir_def, "com.thisisgm.flea.desktop", "{tag}");
            assert_eq!(trash_def, "folio.desktop", "{tag}: CR on skipped Trash must fall back");
        }
    }
}

#[test]
fn malformed_claimed_tokens_reject_surgical_rollback() {
    let mixed_seed = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop\n";
    let present_seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    let trash_hypr = "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n";

    let cases = [
        (
            "mixed-tail-space-after-eq-and-semi",
            Some(mixed_seed),
            None,
            "[Default Applications]\ninode/directory= com.thisisgm.flea.desktop; backup.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n",
            &["folio.desktop"][..],
        ),
        (
            "absent-prefix-space-after-eq",
            None,
            None,
            "[Default Applications]\ninode/directory= com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
            &["folio.desktop"][..],
        ),
        (
            // xdg-mime 1.2.1 skips the padded first token to chosen.desktop; 1.1.3 falls back to folio.desktop.
            "present-prefix-space-after-eq",
            Some(present_seed),
            None,
            "[Default Applications]\ninode/directory= com.thisisgm.flea.desktop;chosen.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n",
            &["chosen.desktop", "folio.desktop"][..],
        ),
        (
            "present-prefix-interior-empty",
            Some(present_seed),
            Some(trash_hypr),
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;;chosen.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n",
            &["com.thisisgm.flea.desktop"][..],
        ),
        (
            "absent-prefix-cr-on-claimed",
            None,
            None,
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\r\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
            &["folio.desktop"][..],
        ),
        (
            "present-prefix-cr-on-claimed",
            Some(present_seed),
            Some(trash_hypr),
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;chosen.desktop\r\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n",
            &["com.thisisgm.flea.desktop"][..],
        ),
    ];

    for (tag, seed, hypr_override, replacement, allowed_dir) in cases {
        let (dir_def, trash_def, _) = run_swap_conflict_case(
            tag,
            seed,
            "x-scheme-handler/trash",
            hypr_override,
            replacement,
        );
        assert!(
            allowed_dir.contains(&dir_def.as_str()),
            "{tag}: expected inode/directory in {allowed_dir:?}, got {dir_def:?}"
        );
        assert_eq!(trash_def, "com.thisisgm.flea.desktop", "{tag}");
    }
}
