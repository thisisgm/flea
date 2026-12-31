// Issue 1130 R3: dangling symlink safety, post-claim 1 MiB bound, and unlocatable override refusal.
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R3_LOCK: Mutex<()> = Mutex::new(());
const MIMEAPPS_MAX: usize = 1024 * 1024;

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_R3_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r3-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin", "home", "config/hypr", "dotfiles", "sysconfig",
            "data/applications", "sysdata/applications", "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r3 test\n").unwrap();
        let entry = |name: &str| {
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;\n"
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

    fn query_default(&self, mime: &str, desktop: &str) -> String {
        let out = self
            .xdg_cmd("xdg-mime", &["query", "default", mime], desktop)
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r3-"))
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

fn comment_line_64() -> String {
    format!("#{}\n", "x".repeat(62))
}

#[test]
fn dangling_symlink_is_refused_and_preserved_on_mismatch_and_first_setter_exit_4() {
    let target = PathBuf::from("../missing/mimeapps.list");

    // Case A: readback mismatch path (Hyprland shadow) must refuse before touching the dangling symlink.
    let sb_mismatch = XdgSandbox::new("dangling-mismatch");
    let link = sb_mismatch.path("config/mimeapps.list");
    symlink(&target, &link).unwrap();
    fs::write(
        sb_mismatch.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();
    let out = sb_mismatch.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert!(
        !out.status.success(),
        "dangling symlink claim must refuse: stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), target);
    drop(sb_mismatch);

    // Case B: first-setter exit 4 must also refuse and preserve the dangling symlink identically.
    let sb_exit4 = XdgSandbox::new("dangling-exit4");
    let link4 = sb_exit4.path("config/mimeapps.list");
    symlink(&target, &link4).unwrap();
    let real = real_xdg_mime();
    write_script(
        &sb_exit4.root,
        "xdg-mime",
        &format!(
            "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ]; then exit 4; fi\nexec '{real}' \"$@\"\n"
        ),
    );
    let out4 = sb_exit4.run_flea(&["--default", "--no-udiskie"], "");
    assert!(!out4.status.success(), "dangling symlink + first-setter exit 4 must refuse");
    assert!(fs::symlink_metadata(&link4).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link4).unwrap(), target);

    // Release on a dangling symlink also refuses without unlinking it.
    let off = sb_exit4.run_flea(&["--default", "off", "--no-udiskie"], "");
    assert!(!off.status.success(), "release on dangling symlink must refuse");
    assert!(fs::symlink_metadata(&link4).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link4).unwrap(), target);
}

#[test]
fn working_symlink_and_genuinely_absent_mimeapps_behave_safely() {
    let sb = XdgSandbox::new("working-symlink");
    let real_file = sb.path("dotfiles/mimeapps.list");
    let seeded = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop;backup.desktop;\n";
    fs::write(&real_file, seeded).unwrap();
    let rel_target = PathBuf::from("../dotfiles/mimeapps.list");
    let link = sb.path("config/mimeapps.list");
    symlink(&rel_target, &link).unwrap();

    let claim = sb.run_flea(&["--default", "--no-udiskie"], "");
    assert!(
        claim.status.success(),
        "working symlink claim failed: stdout={} stderr={}",
        String::from_utf8_lossy(&claim.stdout),
        String::from_utf8_lossy(&claim.stderr)
    );
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(sb.query_default("inode/directory", ""), "com.thisisgm.flea.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "com.thisisgm.flea.desktop");

    let off = sb.run_flea(&["--default", "off", "--no-udiskie"], "");
    assert!(
        off.status.success(),
        "working symlink off failed: stdout={} stderr={}",
        String::from_utf8_lossy(&off.stdout),
        String::from_utf8_lossy(&off.stderr)
    );
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
    let restored = fs::read_to_string(&real_file).unwrap();
    assert!(restored.contains("inode/directory=chosen.desktop;backup.desktop"), "{restored}");
    assert!(restored.contains("x-scheme-handler/trash=chosen.desktop;backup.desktop"), "{restored}");

    // Failed claim on a working symlink rolls back target bytes and keeps the symlink intact.
    fs::write(
        sb.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();
    let failed = sb.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert!(!failed.status.success());
    assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    assert_eq!(fs::read_link(&link).unwrap(), rel_target);
    assert_eq!(fs::read_to_string(&real_file).unwrap(), restored);
    drop(sb);

    // Genuinely absent mimeapps.list: first-setter exit 4 and second-setter exit 4 leave it absent.
    let real = real_xdg_mime();
    for (tag, mime_to_fail) in [
        ("absent-first-exit4", "inode/directory"),
        ("absent-second-exit4", "x-scheme-handler/trash"),
    ] {
        let sb_abs = XdgSandbox::new(tag);
        write_script(
            &sb_abs.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"{mime_to_fail}\" ]; then exit 4; fi\nexec '{real}' \"$@\"\n"
            ),
        );
        let out = sb_abs.run_flea(&["--default", "--no-udiskie"], "");
        assert_eq!(out.status.code(), Some(4), "{tag}");
        assert!(fs::symlink_metadata(sb_abs.path("config/mimeapps.list")).is_err(), "{tag}");
    }
}

#[test]
fn claim_refuses_and_rolls_back_when_result_exceeds_mimeapps_max() {
    let line = comment_line_64();
    assert_eq!(line.len(), 64);

    // Case A: initially empty MIME lists at 1,048,512 bytes (16,383 x 64-byte comments).
    let sb_empty = XdgSandbox::new("max-empty");
    let seed_empty = line.repeat(16_383);
    assert_eq!(seed_empty.len(), 1_048_512);
    assert!(seed_empty.len() <= MIMEAPPS_MAX);
    fs::write(sb_empty.path("config/mimeapps.list"), &seed_empty).unwrap();

    let out_empty = sb_empty.run_flea(&["--default", "--no-udiskie"], "");
    assert!(
        !out_empty.status.success(),
        "empty-list claim exceeding 1 MiB must refuse: stdout={} stderr={}",
        String::from_utf8_lossy(&out_empty.stdout),
        String::from_utf8_lossy(&out_empty.stderr)
    );
    assert_eq!(
        fs::read(sb_empty.path("config/mimeapps.list")).unwrap(),
        seed_empty.as_bytes()
    );
    assert_eq!(sb_empty.query_default("inode/directory", ""), "folio.desktop");
    assert_eq!(sb_empty.query_default("x-scheme-handler/trash", ""), "folio.desktop");
    drop(sb_empty);

    // Case B: explicit lists near 1 MiB where xdg-mime stays <= 1 MiB but merged explicit lists exceed 1 MiB.
    let sb_explicit = XdgSandbox::new("max-explicit");
    let header = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop;backup.desktop;\n";
    let pad_count = (MIMEAPPS_MAX - header.len() - 20) / line.len();
    let mut seed_explicit = format!("{header}{}", line.repeat(pad_count));
    let rem = (MIMEAPPS_MAX - 20) - seed_explicit.len();
    if rem >= 2 {
        seed_explicit.push('#');
        seed_explicit.push_str(&"y".repeat(rem - 2));
        seed_explicit.push('\n');
    }
    assert_eq!(seed_explicit.len(), MIMEAPPS_MAX - 20);
    assert!(seed_explicit.len() + 62 > MIMEAPPS_MAX);
    fs::write(sb_explicit.path("config/mimeapps.list"), &seed_explicit).unwrap();

    let out_explicit = sb_explicit.run_flea(&["--default", "--no-udiskie"], "");
    assert!(
        !out_explicit.status.success(),
        "explicit-list claim exceeding 1 MiB must refuse: stdout={} stderr={}",
        String::from_utf8_lossy(&out_explicit.stdout),
        String::from_utf8_lossy(&out_explicit.stderr)
    );
    assert_eq!(
        fs::read(sb_explicit.path("config/mimeapps.list")).unwrap(),
        seed_explicit.as_bytes()
    );
    assert_eq!(sb_explicit.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_explicit.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
    drop(sb_explicit);

    // Case C: explicit lists that fit <= 1 MiB after claim succeed and remain undoable by --default off.
    let sb_fit = XdgSandbox::new("max-fit");
    let pad_fit = (MIMEAPPS_MAX - header.len() - 128) / line.len();
    let seed_fit = format!("{header}{}", line.repeat(pad_fit));
    fs::write(sb_fit.path("config/mimeapps.list"), &seed_fit).unwrap();
    let claim_fit = sb_fit.run_flea(&["--default", "--no-udiskie"], "");
    assert!(claim_fit.status.success());
    assert!(fs::metadata(sb_fit.path("config/mimeapps.list")).unwrap().len() <= MIMEAPPS_MAX as u64);
    let off_fit = sb_fit.run_flea(&["--default", "off", "--no-udiskie"], "");
    assert!(off_fit.status.success());
    assert_eq!(sb_fit.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb_fit.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
}

#[test]
fn release_refuses_when_flea_remains_active_behind_unlocatable_override() {
    // Case A: absent mimeapps.list + oversized (> 1 MiB) hyprland-mimeapps.list naming Flea for Trash.
    let sb_huge = XdgSandbox::new("off-huge-override");
    let huge_override = format!(
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n{}",
        comment_line_64().repeat(16_384)
    );
    assert!(huge_override.len() > MIMEAPPS_MAX);
    fs::write(sb_huge.path("config/hyprland-mimeapps.list"), &huge_override).unwrap();
    assert_eq!(sb_huge.query_default("inode/directory", "Hyprland"), "folio.desktop");
    assert_eq!(
        sb_huge.query_default("x-scheme-handler/trash", "Hyprland"),
        "com.thisisgm.flea.desktop"
    );

    for attempt in ["first", "repeat"] {
        let off = sb_huge.run_flea(&["--default", "off", "--no-udiskie"], "Hyprland");
        assert!(
            !off.status.success(),
            "{attempt} off must refuse behind oversized override: stdout={} stderr={}",
            String::from_utf8_lossy(&off.stdout),
            String::from_utf8_lossy(&off.stderr)
        );
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert!(stderr.contains("x-scheme-handler/trash"), "{attempt}: {stderr}");
        assert!(stderr.contains("com.thisisgm.flea.desktop"), "{attempt}: {stderr}");
    }
    drop(sb_huge);

    // Case B: applications/defaults.list naming Flea (outside *-mimeapps.list search), with absent and unrelated mimeapps.list.
    let sb_defs = XdgSandbox::new("off-defaults-list");
    fs::remove_file(sb_defs.path("sysdata/applications/mimeapps.list")).unwrap();
    fs::write(
        sb_defs.path("data/applications/defaults.list"),
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    )
    .unwrap();
    assert_eq!(sb_defs.query_default("inode/directory", ""), "com.thisisgm.flea.desktop");
    assert_eq!(sb_defs.query_default("x-scheme-handler/trash", ""), "com.thisisgm.flea.desktop");

    for attempt in ["absent-first", "absent-repeat"] {
        let off = sb_defs.run_flea(&["--default", "off", "--no-udiskie"], "");
        assert!(!off.status.success(), "{attempt} off must refuse with defaults.list");
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert!(stderr.contains("com.thisisgm.flea.desktop"), "{attempt}: {stderr}");
    }

    let unrelated = "[Default Applications]\ntext/plain=backup.desktop\n";
    fs::write(sb_defs.path("config/mimeapps.list"), unrelated).unwrap();
    for attempt in ["unrelated-first", "unrelated-repeat"] {
        let off = sb_defs.run_flea(&["--default", "off", "--no-udiskie"], "");
        assert!(!off.status.success(), "{attempt} off must refuse with unrelated mimeapps.list");
        assert_eq!(fs::read_to_string(sb_defs.path("config/mimeapps.list")).unwrap(), unrelated);
    }
}
