// Issue 1130 R8: whole-claim surgical undo, KDE staging composition, and snapshot-first queries.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R8_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R8_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r8-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r8 test\n").unwrap();
        let entry = |name: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;text/plain;\n"
            )
        };
        for (rel, name) in [
            ("data/applications/com.thisisgm.flea.desktop", "Flea"),
            ("data/applications/chosen.desktop", "Chosen"),
            ("data/applications/backup.desktop", "Backup"),
            ("data/applications/kate.desktop", "Kate"),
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

    fn xdg_cmd(&self, program: &str, args: &[&str], desktop: &str, extra: &[(&str, &str)]) -> Command {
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
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd
    }

    fn run_flea_umask_022(&self, args: &[&str], desktop: &str, extra: &[(&str, &str)]) -> Output {
        let mut sh_args = vec![
            "-c",
            "umask 022; exec \"$@\"",
            "sh",
            env!("CARGO_BIN_EXE_flea"),
        ];
        sh_args.extend_from_slice(args);
        self.xdg_cmd("/bin/sh", &sh_args, desktop, extra)
            .output()
            .unwrap()
    }

    fn query_default(&self, mime: &str, desktop: &str, extra: &[(&str, &str)]) -> String {
        let out = self
            .xdg_cmd(&real_xdg_mime(), &["query", "default", mime], desktop, extra)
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r8-"))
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

fn install_kde_shims(root: &Path) {
    let qtpaths = "if [ \"$1\" = \"--writable-path\" ] && [ \"$2\" = \"ConfigLocation\" ]; then\n  printf '%s\\n' \"$XDG_CONFIG_HOME\"\n  exit 0\nfi\nexit 1\n";
    write_script(root, "qtpaths", qtpaths);
    write_script(root, "qtpaths6", qtpaths);
    write_script(root, "kbuildsycoca6", "exit 0\n");
}

#[test]
fn readback_partial_replacement_preserves_editor_file_for_present_and_absent_seeds() {
    let real = real_xdg_mime();
    let present_seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    let dir_only = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n";
    let trash_only = "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n";

    for (tag, seed, replacement, expect_dir, expect_trash) in [
        ("present-dir-only", Some(present_seed), dir_only, "com.thisisgm.flea.desktop", "folio.desktop"),
        ("present-trash-only", Some(present_seed), trash_only, "folio.desktop", "com.thisisgm.flea.desktop"),
        ("absent-dir-only", None, dir_only, "com.thisisgm.flea.desktop", "folio.desktop"),
        ("absent-trash-only", None, trash_only, "folio.desktop", "com.thisisgm.flea.desktop"),
    ] {
        let sb = XdgSandbox::new(tag);
        let target = sb.path("config/mimeapps.list");
        let editor_tmp = sb.path("config/mimeapps.list.editor");
        let repl_src = sb.path("config/replacement.body");
        let armed = sb.path("armed");
        let fired = sb.path("fired");
        let ino_log = sb.path("editor.ino");
        if let Some(body) = seed {
            fs::write(&target, body).unwrap();
            fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        }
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
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  : > '{armed}'\n  exit 0\nfi\nif [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ -f '{armed}' ]; then\n  rm -f '{armed}'\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  : > '{fired}'\nfi\nexec '{real}' \"$@\"\n",
                armed = armed.display(),
                src = repl_src.display(),
                tmp = editor_tmp.display(),
                ino = ino_log.display(),
                target = target.display(),
                fired = fired.display(),
            ),
        );

        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland", &[]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "{tag}: shadowed claim must fail: stdout={} stderr={stderr}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(fired.is_file(), "{tag}: readback swap hook must have fired");
        let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
        let meta = fs::metadata(&target).unwrap();
        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            replacement,
            "{tag}: partial editor replacement bytes must stay untouched"
        );
        assert_eq!(meta.ino(), expected_ino, "{tag}: editor inode must stay untouched");
        assert_eq!(
            meta.permissions().mode() & 0o777,
            0o600,
            "{tag}: editor mode 0600 must stay untouched"
        );
        assert_eq!(sb.query_default("inode/directory", "", &[]), expect_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", "", &[]), expect_trash, "{tag}");
        assert_eq!(sb.query_default("text/plain", "", &[]), "backup.desktop", "{tag}");
    }
}

#[test]
fn kde_claim_and_release_handle_added_associations_for_absent_and_seeded_files() {
    let kde_env = [("KDE_SESSION_VERSION", "6")];

    // Case 1: absent mimeapps.list under KDE Plasma 6.
    let sb_abs = XdgSandbox::new("kde-absent");
    install_kde_shims(&sb_abs.root);
    let target_abs = sb_abs.path("config/mimeapps.list");
    let claim_abs = sb_abs.run_flea_umask_022(&["--default", "--no-udiskie"], "KDE", &kde_env);
    assert!(
        claim_abs.status.success(),
        "KDE absent claim failed: stdout={} stderr={}",
        String::from_utf8_lossy(&claim_abs.stdout),
        String::from_utf8_lossy(&claim_abs.stderr)
    );
    assert_eq!(sb_abs.query_default("inode/directory", "KDE", &kde_env), "com.thisisgm.flea.desktop");
    assert_eq!(sb_abs.query_default("x-scheme-handler/trash", "KDE", &kde_env), "com.thisisgm.flea.desktop");
    let body_abs = fs::read_to_string(&target_abs).unwrap();
    assert!(!body_abs.contains("[Added Associations]"), "unexpected [Added Associations]:\n{body_abs}");
    assert!(body_abs.contains("[Default Applications]\n"), "{body_abs}");

    let off_abs = sb_abs.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "KDE", &kde_env);
    assert!(
        off_abs.status.success(),
        "KDE absent off failed: stdout={} stderr={}",
        String::from_utf8_lossy(&off_abs.stdout),
        String::from_utf8_lossy(&off_abs.stderr)
    );
    assert_eq!(sb_abs.query_default("inode/directory", "KDE", &kde_env), "folio.desktop");
    assert_eq!(sb_abs.query_default("x-scheme-handler/trash", "KDE", &kde_env), "folio.desktop");
    drop(sb_abs);

    // Case 2: seeded mimeapps.list with chosen.desktop defaults and unrelated [Added Associations].
    let sb_seed = XdgSandbox::new("kde-seeded");
    install_kde_shims(&sb_seed.root);
    let target_seed = sb_seed.path("config/mimeapps.list");
    let added_block = "[Added Associations]\ntext/plain=kate.desktop;\n";
    let seed = format!(
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n\n{added_block}"
    );
    fs::write(&target_seed, &seed).unwrap();
    fs::set_permissions(&target_seed, fs::Permissions::from_mode(0o600)).unwrap();

    let claim_seed = sb_seed.run_flea_umask_022(&["--default", "--no-udiskie"], "KDE", &kde_env);
    assert!(
        claim_seed.status.success(),
        "KDE seeded claim failed: stdout={} stderr={}",
        String::from_utf8_lossy(&claim_seed.stdout),
        String::from_utf8_lossy(&claim_seed.stderr)
    );
    assert_eq!(sb_seed.query_default("inode/directory", "KDE", &kde_env), "com.thisisgm.flea.desktop");
    assert_eq!(sb_seed.query_default("x-scheme-handler/trash", "KDE", &kde_env), "com.thisisgm.flea.desktop");
    let body_claimed = fs::read_to_string(&target_seed).unwrap();
    assert!(
        body_claimed.ends_with(&format!("\n{added_block}")),
        "unrelated [Added Associations] must be preserved verbatim:\n{body_claimed}"
    );
    assert_eq!(fs::metadata(&target_seed).unwrap().permissions().mode() & 0o777, 0o600);

    let off_seed = sb_seed.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "KDE", &kde_env);
    assert!(
        off_seed.status.success(),
        "KDE seeded off failed: stdout={} stderr={}",
        String::from_utf8_lossy(&off_seed.stdout),
        String::from_utf8_lossy(&off_seed.stderr)
    );
    assert_eq!(sb_seed.query_default("inode/directory", "KDE", &kde_env), "chosen.desktop");
    assert_eq!(sb_seed.query_default("x-scheme-handler/trash", "KDE", &kde_env), "chosen.desktop");
    let body_restored = fs::read_to_string(&target_seed).unwrap();
    assert!(
        body_restored.ends_with(&format!("\n{added_block}")),
        "unrelated [Added Associations] must survive off verbatim:\n{body_restored}"
    );
    assert_eq!(fs::metadata(&target_seed).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn concurrent_swap_between_initial_queries_fails_closed_without_claiming_already_flea() {
    let real = real_xdg_mime();
    let initial = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    let swapped = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";

    let sb = XdgSandbox::new("swap-between-queries");
    let target = sb.path("config/mimeapps.list");
    let swap_src = sb.path("config/swapped.body");
    let swap_tmp = sb.path("config/mimeapps.list.swap");
    let swapped_flag = sb.path("swapped.flag");
    let ino_log = sb.path("swap.ino");
    fs::write(&target, initial).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    fs::write(&swap_src, swapped).unwrap();

    write_script(
        &sb.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ ! -f '{flag}' ]; then\n  out=\"$('{real}' \"$@\")\" || exit $?\n  cp '{src}' '{tmp}'\n  chmod 0600 '{tmp}'\n  stat -c '%i' '{tmp}' > '{ino}'\n  mv '{tmp}' '{target}'\n  : > '{flag}'\n  printf '%s\\n' \"$out\"\n  exit 0\nfi\nexec '{real}' \"$@\"\n",
            flag = swapped_flag.display(),
            src = swap_src.display(),
            tmp = swap_tmp.display(),
            ino = ino_log.display(),
            target = target.display(),
        ),
    );

    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "", &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(swapped_flag.is_file(), "swap hook must have fired on first query");
    assert!(
        !out.status.success(),
        "concurrent swap between initial queries must fail closed: stdout={stdout} stderr={stderr}"
    );
    assert!(
        !stdout.contains("already com.thisisgm.flea.desktop"),
        "must not falsely report already Flea on stdout: {stdout}"
    );
    assert!(
        stderr.contains("concurrently") && stderr.contains("left untouched"),
        "stderr must report concurrent modification: {stderr}"
    );
    let expected_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
    let meta = fs::metadata(&target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), swapped, "swapped file must stay untouched");
    assert_eq!(meta.ino(), expected_ino, "swapped inode must stay untouched");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600, "swapped mode 0600 must stay untouched");
    assert_eq!(sb.query_default("inode/directory", "", &[]), "chosen.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", "", &[]), "com.thisisgm.flea.desktop");
}
