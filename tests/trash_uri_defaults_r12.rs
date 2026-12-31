// Issue 1130 R12: validate release upfront and reject backslash escapes across claim/release/rollback.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R12_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R12_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("flea-test-mime-r12-{tag}-{}-{nonce}", std::process::id()));
        for dir in ["bin", "home", "config/hypr", "sysconfig", "data/applications", "sysdata/applications", "state"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r12 test\n").unwrap();
        let entry = |name: &str| format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;text/plain;\n"
        );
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
        ).unwrap();
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        ).unwrap();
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
        let mut sh_args = vec!["-c", "umask 022; exec \"$@\"", "sh", env!("CARGO_BIN_EXE_flea")];
        sh_args.extend_from_slice(args);
        self.xdg_cmd("/bin/sh", &sh_args, desktop).output().unwrap()
    }

    fn query_default(&self, mime: &str, desktop: &str) -> String {
        let out = self
            .xdg_cmd(&real_tool("xdg-mime").expect("xdg-mime"), &["query", "default", mime], desktop)
            .output()
            .unwrap();
        assert!(out.status.success(), "xdg-mime query failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn query_gio_default(&self, mime: &str, desktop: &str) -> Option<String> {
        let gio = real_tool("gio")?;
        let out = self.xdg_cmd(&gio, &["mime", mime], desktop).output().unwrap();
        assert!(out.status.success(), "gio mime failed: {}", String::from_utf8_lossy(&out.stderr));
        let first = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").to_string();
        Some(first.split_once(": ").map_or_else(String::new, |(_, id)| id.trim().to_string()))
    }

    fn seed_mimeapps(&self, body: &str) -> (PathBuf, u64) {
        let target = self.path("config/mimeapps.list");
        fs::write(&target, body).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        (target.clone(), fs::metadata(&target).unwrap().ino())
    }
}

impl Drop for XdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flea-test-mime-r12-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn write_script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

fn real_tool(name: &str) -> Option<String> {
    let out = Command::new("sh").args(["-c", &format!("command -v {name}")]).output().unwrap();
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!path.is_empty()).then_some(path)
}

fn assert_file_untouched(path: &Path, expected_body: &str, expected_ino: u64, tag: &str) {
    let meta = fs::metadata(path).unwrap();
    assert_eq!(fs::read(path).unwrap(), expected_body.as_bytes(), "{tag}: bytes changed");
    assert_eq!(meta.ino(), expected_ino, "{tag}: inode changed");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{tag}: mode changed");
}

fn install_readback_swap(sb: &XdgSandbox, target: &Path, replacement: &str) -> (PathBuf, PathBuf) {
    let real = real_tool("xdg-mime").expect("xdg-mime");
    let armed = sb.path("armed");
    let fired = sb.path("fired");
    let ino_log = sb.path("editor.ino");
    let repl_src = sb.path("config/replacement.body");
    let editor_tmp = sb.path("config/mimeapps.list.editor");
    fs::write(&repl_src, replacement).unwrap();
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
    (fired, ino_log)
}

#[test]
fn release_refuses_padded_handlers_both_directions_with_controls() {
    let padded_cases = [
        (
            "release-padded-trash",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash= chosen.desktop;backup.desktop;com.thisisgm.flea.desktop;\ntext/plain=backup.desktop\n",
            "x-scheme-handler/trash",
            &["com.thisisgm.flea.desktop"][..],
            &["backup.desktop", "folio.desktop"][..],
        ),
        (
            "release-padded-dir",
            "[Default Applications]\ninode/directory= chosen.desktop;backup.desktop;com.thisisgm.flea.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;backup.desktop;\ntext/plain=backup.desktop\n",
            "inode/directory",
            &["backup.desktop", "folio.desktop"][..],
            &["com.thisisgm.flea.desktop"][..],
        ),
    ];
    for (tag, seed, bad_mime, allowed_dir, allowed_trash) in padded_cases {
        let sb = XdgSandbox::new(tag);
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let before_dir = sb.query_default("inode/directory", "");
        let before_trash = sb.query_default("x-scheme-handler/trash", "");
        assert!(allowed_dir.contains(&before_dir.as_str()), "{tag}: dir={before_dir:?}");
        assert!(allowed_trash.contains(&before_trash.as_str()), "{tag}: trash={before_trash:?}");
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop", "{tag}");
        let gio_before = (
            sb.query_gio_default("inode/directory", ""),
            sb.query_gio_default("x-scheme-handler/trash", ""),
            sb.query_gio_default("text/plain", ""),
        );
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{tag}: release must refuse: {stderr}");
        assert!(stderr.contains(bad_mime), "{tag}: stderr must name {bad_mime}: {stderr}");
        assert_file_untouched(&target, seed, before_ino, tag);
        assert_eq!(sb.query_default("inode/directory", ""), before_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), before_trash, "{tag}");
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop", "{tag}");
        assert_eq!(sb.query_gio_default("inode/directory", ""), gio_before.0, "{tag}");
        assert_eq!(sb.query_gio_default("x-scheme-handler/trash", ""), gio_before.1, "{tag}");
        assert_eq!(sb.query_gio_default("text/plain", ""), gio_before.2, "{tag}");
    }

    // Control (a): unpadded multi-handler list removes Flea cleanly and keeps backup.desktop first.
    {
        let sb = XdgSandbox::new("release-unpadded-control");
        let seed = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash=backup.desktop;com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n";
        let (target, _) = sb.seed_mimeapps(seed);
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        assert!(out.status.success(), "unpadded release must succeed: {}", String::from_utf8_lossy(&out.stderr));
        let body = fs::read_to_string(&target).unwrap();
        assert!(body.contains("inode/directory=backup.desktop\n"), "{body}");
        assert!(body.contains("x-scheme-handler/trash=backup.desktop;chosen.desktop\n"), "{body}");
        assert!(!body.contains("com.thisisgm.flea.desktop"), "{body}");
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(sb.query_default("inode/directory", ""), "backup.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "backup.desktop");
        if let Some(gio_trash) = sb.query_gio_default("x-scheme-handler/trash", "") {
            assert_eq!(gio_trash, "backup.desktop");
        }
    }

    // Control (b): no-Flea off remains a clean no-op even when a padded line is present.
    {
        let sb = XdgSandbox::new("release-no-flea-padded-noop");
        let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash= chosen.desktop;backup.desktop;\ntext/plain=backup.desktop\n";
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let before_trash = sb.query_default("x-scheme-handler/trash", "");
        assert!(matches!(before_trash.as_str(), "backup.desktop" | "folio.desktop"), "{before_trash}");
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        assert!(out.status.success(), "no-Flea off must be a no-op: {}", String::from_utf8_lossy(&out.stderr));
        assert_file_untouched(&target, seed, before_ino, "no-flea-noop");
        assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), before_trash);
    }
}

#[test]
fn escaped_semicolon_refuses_claim_and_release_with_dedup_control() {
    let real = real_tool("xdg-mime").expect("xdg-mime");

    // Claim refusal: escaped semicolon in Trash prior must refuse upfront before any setter runs.
    {
        let sb = XdgSandbox::new("claim-escaped-semi");
        let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=missing\\;backup.desktop;backup.desktop;chosen.desktop;\ntext/plain=backup.desktop\n";
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let setter_called = sb.path("setter.called");
        write_script(
            &sb.root,
            "xdg-mime",
            &format!("if [ \"$1\" = \"default\" ]; then : > '{}'; fi\nexec '{real}' \"$@\"\n", setter_called.display()),
        );
        assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
        let before_trash = sb.query_default("x-scheme-handler/trash", "");
        assert!(matches!(before_trash.as_str(), "backup.desktop" | "folio.desktop"), "{before_trash}");
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop");
        let gio_before = sb.query_gio_default("x-scheme-handler/trash", "");
        if let Some(ref gio_trash) = gio_before {
            assert_eq!(gio_trash, "backup.desktop");
        }
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "escaped prior must refuse claim: {stderr}");
        assert!(stderr.contains("x-scheme-handler/trash"), "{stderr}");
        assert!(!setter_called.exists(), "must refuse before xdg-mime default");
        assert_file_untouched(&target, seed, before_ino, "claim-escaped");
        assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), before_trash);
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop");
        assert_eq!(sb.query_gio_default("x-scheme-handler/trash", ""), gio_before);
    }

    // Release refusal: escaped semicolon on a line naming Flea must refuse upfront without writing.
    {
        let sb = XdgSandbox::new("release-escaped-semi");
        let seed = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash=missing\\;backup.desktop;com.thisisgm.flea.desktop;backup.desktop;\ntext/plain=backup.desktop\n";
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let before_trash = sb.query_default("x-scheme-handler/trash", "");
        assert!(matches!(before_trash.as_str(), "backup.desktop" | "folio.desktop"), "{before_trash}");
        let gio_before = (
            sb.query_gio_default("inode/directory", ""),
            sb.query_gio_default("x-scheme-handler/trash", ""),
        );
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "escaped release must refuse: {stderr}");
        assert!(stderr.contains("x-scheme-handler/trash"), "{stderr}");
        assert_file_untouched(&target, seed, before_ino, "release-escaped");
        assert_eq!(sb.query_default("inode/directory", ""), "com.thisisgm.flea.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), before_trash);
        assert_eq!(sb.query_gio_default("inode/directory", ""), gio_before.0);
        assert_eq!(sb.query_gio_default("x-scheme-handler/trash", ""), gio_before.1);
    }

    // Control: ordinary deduplication backup.desktop;backup.desktop;chosen.desktop; round-trips cleanly.
    {
        let sb = XdgSandbox::new("dedup-control");
        let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=backup.desktop;backup.desktop;chosen.desktop;\ntext/plain=backup.desktop\n";
        let (target, _) = sb.seed_mimeapps(seed);
        let claim = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
        assert!(claim.status.success(), "dedup claim failed: {}", String::from_utf8_lossy(&claim.stderr));
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "com.thisisgm.flea.desktop");
        if let Some(gio_t) = sb.query_gio_default("x-scheme-handler/trash", "") {
            assert_eq!(gio_t, "com.thisisgm.flea.desktop");
        }
        let off = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        assert!(off.status.success(), "dedup off failed: {}", String::from_utf8_lossy(&off.stderr));
        let body = fs::read_to_string(&target).unwrap();
        assert!(body.contains("x-scheme-handler/trash=backup.desktop;chosen.desktop\n"), "{body}");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "backup.desktop");
        if let Some(gio_t) = sb.query_gio_default("x-scheme-handler/trash", "") {
            assert_eq!(gio_t, "backup.desktop");
        }
    }
}

#[test]
fn escaped_semicolon_refuses_surgical_rollback_with_ordinary_control() {
    let hypr_override = "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n";

    // Escaped semicolon in readback replacement must refuse surgical rollback and preserve editor file.
    {
        let sb = XdgSandbox::new("rollback-escaped-semi");
        let seed = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
        let replacement = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;chosen.desktop;missing\\;backup.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n";
        let (target, _) = sb.seed_mimeapps(seed);
        fs::write(sb.path("config/hyprland-mimeapps.list"), hypr_override).unwrap();
        let (fired, ino_log) = install_readback_swap(&sb, &target, replacement);
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "Hyprland override must fail claim");
        assert!(fired.is_file(), "readback swap hook must have fired");
        assert!(
            stderr.contains("replaced or modified concurrently") && stderr.contains("left untouched"),
            "escaped replacement must conflict without rollback overwrite: {stderr}"
        );
        let editor_ino: u64 = fs::read_to_string(&ino_log).unwrap().trim().parse().unwrap();
        assert_file_untouched(&target, replacement, editor_ino, "rollback-escaped");
        assert_eq!(sb.query_default("inode/directory", ""), "com.thisisgm.flea.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "com.thisisgm.flea.desktop");
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop");
        if let Some(gio_dir) = sb.query_gio_default("inode/directory", "") {
            assert_eq!(gio_dir, "com.thisisgm.flea.desktop");
        }
    }

    // Control: ordinary tail reorder, deletion, and append during readback still roll back cleanly.
    {
        let sb = XdgSandbox::new("rollback-ordinary-control");
        let seed = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;folio.desktop;\nx-scheme-handler/trash=chosen.desktop;\n";
        let replacement = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;backup.desktop;chosen.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;folio.desktop;\ntext/plain=backup.desktop\n";
        let (target, _) = sb.seed_mimeapps(seed);
        fs::write(sb.path("config/hyprland-mimeapps.list"), hypr_override).unwrap();
        let (fired, _) = install_readback_swap(&sb, &target, replacement);
        let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "Hyprland override must fail claim");
        assert!(fired.is_file(), "readback hook must have fired");
        assert!(!stderr.contains("rollback of"), "ordinary surgical rollback must succeed: {stderr}");
        let body = fs::read_to_string(&target).unwrap();
        assert!(body.contains("inode/directory=backup.desktop;chosen.desktop\n"), "{body}");
        assert!(body.contains("x-scheme-handler/trash=chosen.desktop;folio.desktop\n"), "{body}");
        assert!(body.contains("text/plain=backup.desktop\n"), "{body}");
        assert!(!body.contains("com.thisisgm.flea.desktop"), "{body}");
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(sb.query_default("inode/directory", ""), "backup.desktop");
        assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
        assert_eq!(sb.query_default("text/plain", ""), "backup.desktop");
    }
}
