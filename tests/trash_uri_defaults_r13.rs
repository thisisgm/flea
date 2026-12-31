// Issue 1130 R13: detect raw Flea mentions on claimed keys before release declares a no-op.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R13_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R13_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("flea-test-mime-r13-{tag}-{}-{nonce}", std::process::id()));
        for dir in ["bin", "home", "config/hypr", "sysconfig", "data/applications", "sysdata/applications", "state"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r13 test\n").unwrap();
        let entry = |name: &str| format!(
            "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;text/plain;\n"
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
        flea::executable_file::write(&root.join("bin/hyprctl"), b"#!/bin/sh\nexit 1\n", 0o700).unwrap();
        Self { root, _lock }
    }

    fn path(&self, rel: &str) -> PathBuf { self.root.join(rel) }

    fn xdg_cmd(&self, program: &str, args: &[&str]) -> Command {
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
        cmd
    }

    fn run_flea_umask_022(&self, args: &[&str]) -> Output {
        let mut sh_args = vec!["-c", "umask 022; exec \"$@\"", "sh", env!("CARGO_BIN_EXE_flea")];
        sh_args.extend_from_slice(args);
        self.xdg_cmd("/bin/sh", &sh_args).output().unwrap()
    }

    fn query_default(&self, mime: &str) -> String {
        let out = self.xdg_cmd(&real_tool("xdg-mime").expect("xdg-mime"), &["query", "default", mime]).output().unwrap();
        assert!(out.status.success(), "xdg-mime query failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn query_gio_default(&self, mime: &str) -> Option<String> {
        let gio = real_tool("gio")?;
        let out = self.xdg_cmd(&gio, &["mime", mime]).output().unwrap();
        assert!(out.status.success(), "gio mime failed: {}", String::from_utf8_lossy(&out.stderr));
        let stdout = String::from_utf8_lossy(&out.stdout);
        let first = stdout.lines().next().unwrap_or("");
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
                && self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flea-test-mime-r13-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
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

#[test]
fn release_refuses_padded_key_before_equals_both_directions_with_controls() {
    let refusal_cases = [
        (
            "trash-space-before-eq",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash =com.thisisgm.flea.desktop;backup.desktop;\ntext/plain=backup.desktop\n",
            "x-scheme-handler/trash",
            ("chosen.desktop", "folio.desktop"),
            ("chosen.desktop", "com.thisisgm.flea.desktop"),
        ),
        (
            "trash-tab-before-eq",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash\t=com.thisisgm.flea.desktop;backup.desktop;\ntext/plain=backup.desktop\n",
            "x-scheme-handler/trash",
            ("chosen.desktop", "folio.desktop"),
            ("chosen.desktop", "com.thisisgm.flea.desktop"),
        ),
        (
            "dir-space-before-eq",
            "[Default Applications]\ninode/directory =com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop\ntext/plain=backup.desktop\n",
            "inode/directory",
            ("folio.desktop", "chosen.desktop"),
            ("com.thisisgm.flea.desktop", "chosen.desktop"),
        ),
        (
            "dir-tab-before-eq",
            "[Default Applications]\ninode/directory\t=com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop\ntext/plain=backup.desktop\n",
            "inode/directory",
            ("folio.desktop", "chosen.desktop"),
            ("com.thisisgm.flea.desktop", "chosen.desktop"),
        ),
    ];
    for (tag, seed, bad_mime, (xdg_dir, xdg_trash), (gio_dir, gio_trash)) in refusal_cases {
        let sb = XdgSandbox::new(tag);
        let (target, before_ino) = sb.seed_mimeapps(seed);
        assert_eq!(sb.query_default("inode/directory"), xdg_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash"), xdg_trash, "{tag}");
        assert_eq!(sb.query_default("text/plain"), "backup.desktop", "{tag}");
        if let Some(actual) = sb.query_gio_default("inode/directory") { assert_eq!(actual, gio_dir, "{tag}: gio dir before"); }
        if let Some(actual) = sb.query_gio_default("x-scheme-handler/trash") { assert_eq!(actual, gio_trash, "{tag}: gio trash before"); }
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{tag}: release must refuse: {stderr}");
        assert!(stderr.contains(bad_mime), "{tag}: stderr must name {bad_mime}: {stderr}");
        assert_file_untouched(&target, seed, before_ino, tag);
        assert_eq!(sb.query_default("inode/directory"), xdg_dir, "{tag}");
        assert_eq!(sb.query_default("x-scheme-handler/trash"), xdg_trash, "{tag}");
        assert_eq!(sb.query_default("text/plain"), "backup.desktop", "{tag}");
        if let Some(actual) = sb.query_gio_default("inode/directory") { assert_eq!(actual, gio_dir, "{tag}: gio dir after"); }
        if let Some(actual) = sb.query_gio_default("x-scheme-handler/trash") { assert_eq!(actual, gio_trash, "{tag}: gio trash after"); }
    }

    // Control (a): padded no-Flea keys and [Added Associations] Flea lines stay genuine no-ops.
    for (tag, seed) in [
        ("noop-padded-key-no-flea", "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash =backup.desktop;\ntext/plain=backup.desktop\n"),
        ("noop-padded-val-no-flea", "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash= chosen.desktop;backup.desktop;\ntext/plain=backup.desktop\n"),
        ("noop-added-section-flea", "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=backup.desktop\n[Added Associations]\nx-scheme-handler/trash =com.thisisgm.flea.desktop;\n"),
    ] {
        let sb = XdgSandbox::new(tag);
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"]);
        assert!(out.status.success(), "{tag}: no-Flea off must be a no-op: {}", String::from_utf8_lossy(&out.stderr));
        assert_file_untouched(&target, seed, before_ino, tag);
    }

    // Control (b): removing the space lets ordinary off remove Flea cleanly in both readers.
    for (tag, seed, released_mime, kept_mime) in [
        ("unpadded-trash-control", "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop;backup.desktop;\ntext/plain=backup.desktop\n", "x-scheme-handler/trash", "inode/directory"),
        ("unpadded-dir-control", "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop\ntext/plain=backup.desktop\n", "inode/directory", "x-scheme-handler/trash"),
    ] {
        let sb = XdgSandbox::new(tag);
        let (target, _) = sb.seed_mimeapps(seed);
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"]);
        assert!(out.status.success(), "{tag}: unpadded off must succeed: {}", String::from_utf8_lossy(&out.stderr));
        let body = fs::read_to_string(&target).unwrap();
        assert!(!body.contains("com.thisisgm.flea.desktop"), "{tag}: {body}");
        assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(sb.query_default(released_mime), "backup.desktop", "{tag}");
        assert_eq!(sb.query_default(kept_mime), "chosen.desktop", "{tag}");
        if let Some(actual) = sb.query_gio_default(released_mime) { assert_eq!(actual, "backup.desktop", "{tag}: gio released"); }
        if let Some(actual) = sb.query_gio_default(kept_mime) { assert_eq!(actual, "chosen.desktop", "{tag}: gio kept"); }
    }
}

#[test]
fn release_refuses_escaped_flea_token_and_malformed_defaults_header() {
    let cases = [
        (
            "escaped-flea-token",
            "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\\;backup.desktop;\ntext/plain=backup.desktop\n",
            "x-scheme-handler/trash",
        ),
        (
            "malformed-defaults-header",
            "[Default Applications]extra\ninode/directory=chosen.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop;backup.desktop;\n",
            "[Default Applications]",
        ),
    ];
    for (tag, seed, expected_err) in cases {
        let sb = XdgSandbox::new(tag);
        let (target, before_ino) = sb.seed_mimeapps(seed);
        let xdg_before = (sb.query_default("inode/directory"), sb.query_default("x-scheme-handler/trash"));
        let gio_before = (sb.query_gio_default("inode/directory"), sb.query_gio_default("x-scheme-handler/trash"));
        let out = sb.run_flea_umask_022(&["--default", "off", "--no-udiskie"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{tag}: release must refuse: {stderr}");
        assert!(stderr.contains(expected_err), "{tag}: stderr must name {expected_err}: {stderr}");
        assert_file_untouched(&target, seed, before_ino, tag);
        assert_eq!((sb.query_default("inode/directory"), sb.query_default("x-scheme-handler/trash")), xdg_before, "{tag}");
        assert_eq!((sb.query_gio_default("inode/directory"), sb.query_gio_default("x-scheme-handler/trash")), gio_before, "{tag}");
    }
}
