// Issue 1130 R2: atomic/reversible two-MIME claim & verified release with real and failing xdg-mime.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_LOCK: Mutex<()> = Mutex::new(());

struct RealXdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl RealXdgSandbox {
    fn new(tag: &str) -> Self {
        let _lock = REAL_MIME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r2-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r2 test\n").unwrap();
        for (id, name) in [
            ("com.thisisgm.flea.desktop", "Flea"),
            ("chosen.desktop", "Chosen"),
            ("backup.desktop", "Backup"),
            ("edited.desktop", "Edited"),
        ] {
            fs::write(
                root.join("data/applications").join(id),
                format!(
                    "[Desktop Entry]\nType=Application\nName={name}\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;\n"
                ),
            )
            .unwrap();
        }
        fs::write(
            root.join("sysdata/applications/folio.desktop"),
            "[Desktop Entry]\nType=Application\nName=Folio\nExec=/usr/bin/true\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        )
        .unwrap();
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

    fn base_path(&self) -> String {
        let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        format!("{}:{inherited}", self.path("bin").display())
    }

    fn run_flea(&self, args: &[&str], desktop: &str) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_flea"));
        cmd.args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_CONFIG_DIRS", self.path("sysconfig"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", self.base_path())
            .env("LC_ALL", "C");
        if !desktop.is_empty() {
            cmd.env("XDG_CURRENT_DESKTOP", desktop);
        }
        cmd.output().unwrap()
    }

    fn query_default(&self, mime: &str, desktop: &str) -> String {
        let mut cmd = Command::new("xdg-mime");
        cmd.args(["query", "default", mime])
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_CONFIG_DIRS", self.path("sysconfig"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("PATH", self.base_path())
            .env("LC_ALL", "C");
        if !desktop.is_empty() {
            cmd.env("XDG_CURRENT_DESKTOP", desktop);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "xdg-mime query failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Drop for RealXdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self
                    .root
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("flea-test-mime-r2-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn write_script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

#[test]
fn hyprland_trash_override_refuses_and_leaves_generic_mimeapps_untouched() {
    let sb = RealXdgSandbox::new("hyprland-shadow");
    let generic = "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\ntext/plain=backup.desktop\n";
    fs::write(sb.path("config/mimeapps.list"), generic).unwrap();
    fs::write(
        sb.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
    )
    .unwrap();

    let out = sb.run_flea(&["--default", "--no-udiskie"], "Hyprland");
    assert!(
        !out.status.success(),
        "expected refusal under Hyprland shadow, stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("hyprland-mimeapps.list"), "{stderr}");
    // Exact pre-attempt bytes restored so neither key was left altered or hidden-claimed.
    assert_eq!(
        fs::read_to_string(sb.path("config/mimeapps.list")).unwrap(),
        generic
    );
    assert_eq!(sb.query_default("inode/directory", "Other"), "chosen.desktop");
    assert_eq!(
        sb.query_default("x-scheme-handler/trash", "Other"),
        "chosen.desktop"
    );
}

#[test]
fn exit_4_on_second_setter_or_readback_rolls_back_first_key_cleanly() {
    let real_xdg = String::from_utf8_lossy(
        &Command::new("sh")
            .args(["-c", "command -v xdg-mime"])
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .to_string();
    assert!(!real_xdg.is_empty(), "real xdg-mime must be installed");
    let install_failing = |sb: &RealXdgSandbox, fail_mode: &str| {
        let count_file = sb.path("query-count");
        write_script(
            &sb.root,
            "xdg-mime",
            &format!(
                r#"if [ "{fail_mode}" = "second-default" ] && [ "$1" = "default" ] && [ "$3" = "x-scheme-handler/trash" ]; then exit 4; fi
if [ "{fail_mode}" = "second-readback" ] && [ "$1" = "query" ] && [ "$3" = "x-scheme-handler/trash" ]; then
  n=$(cat '{count}' 2>/dev/null || echo 0); n=$((n + 1)); printf '%s' "$n" > '{count}'
  if [ "$n" -ge 2 ]; then exit 4; fi
fi
exec '{real_xdg}' "$@"
"#,
                count = count_file.display()
            ),
        );
    };
    for fail_mode in ["second-default", "second-readback"] {
        // Case A: pre-existing mimeapps.list restored verbatim.
        let sb = RealXdgSandbox::new(&format!("fail-existing-{fail_mode}"));
        let prior = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop;backup.desktop;\n";
        fs::write(sb.path("config/mimeapps.list"), prior).unwrap();
        install_failing(&sb, fail_mode);
        let out = sb.run_flea(&["--default", "--no-udiskie"], "");
        assert_eq!(out.status.code(), Some(4), "{fail_mode}");
        assert_eq!(
            fs::read_to_string(sb.path("config/mimeapps.list")).unwrap(),
            prior,
            "{fail_mode}: prior mimeapps.list must be rolled back verbatim"
        );
        drop(sb);

        // Case B: absent mimeapps.list removed cleanly if claim created it before failing.
        let sb_new = RealXdgSandbox::new(&format!("fail-absent-{fail_mode}"));
        install_failing(&sb_new, fail_mode);
        let out_new = sb_new.run_flea(&["--default", "--no-udiskie"], "");
        assert_eq!(out_new.status.code(), Some(4), "{fail_mode} absent");
        assert!(
            !sb_new.path("config/mimeapps.list").exists(),
            "{fail_mode}: newly created mimeapps.list must be removed on rollback"
        );
    }
}

#[test]
fn release_refuses_when_desktop_override_still_names_flea() {
    let sb = RealXdgSandbox::new("release-shadow");
    fs::write(
        sb.path("config/mimeapps.list"),
        "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    )
    .unwrap();
    fs::write(
        sb.path("config/hyprland-mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;\n",
    )
    .unwrap();

    let out = sb.run_flea(&["--default", "off", "--no-udiskie"], "Hyprland");
    assert!(
        !out.status.success(),
        "release must refuse when desktop override still names Flea; stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("hyprland-mimeapps.list"), "{stderr}");
    assert!(stderr.contains("x-scheme-handler/trash"), "{stderr}");

    // Oversize (> 1 MiB) mimeapps.list is rejected cleanly on both claim and release without writes.
    let huge = vec![b'#'; 1024 * 1024 + 64];
    fs::write(sb.path("config/mimeapps.list"), &huge).unwrap();
    for args in [
        &["--default", "--no-udiskie"][..],
        &["--default", "off", "--no-udiskie"][..],
    ] {
        let big = sb.run_flea(args, "");
        assert!(!big.status.success(), "{args:?} must refuse > 1 MiB mimeapps.list");
        assert_eq!(fs::read(sb.path("config/mimeapps.list")).unwrap().len(), huge.len());
    }
}

#[test]
fn claim_repeat_off_preserves_explicit_user_lists_edits_and_never_pins_system_fallback() {
    // Part 1: explicit multi-handler user lists over distinct system fallback (folio.desktop).
    let sb = RealXdgSandbox::new("preserve-user-lists");
    let seeded = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop;backup.desktop;\ntext/plain=backup.desktop\n\n[Added Associations]\ninode/directory=chosen.desktop;\n";
    fs::write(sb.path("config/mimeapps.list"), seeded).unwrap();
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(
        sb.query_default("x-scheme-handler/trash", ""),
        "chosen.desktop"
    );

    let claim = sb.run_flea(&["--default", "--no-udiskie"], "");
    assert!(
        claim.status.success(),
        "claim failed: stdout={} stderr={}",
        String::from_utf8_lossy(&claim.stdout),
        String::from_utf8_lossy(&claim.stderr)
    );
    assert_eq!(
        sb.query_default("inode/directory", ""),
        "com.thisisgm.flea.desktop"
    );
    assert_eq!(
        sb.query_default("x-scheme-handler/trash", ""),
        "com.thisisgm.flea.desktop"
    );
    let claimed_text = fs::read_to_string(sb.path("config/mimeapps.list")).unwrap();
    assert!(
        claimed_text
            .contains("inode/directory=com.thisisgm.flea.desktop;chosen.desktop;backup.desktop;"),
        "{claimed_text}"
    );
    assert!(
        claimed_text.contains(
            "x-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;backup.desktop;"
        ),
        "{claimed_text}"
    );
    assert!(!claimed_text.contains("folio.desktop"), "{claimed_text}");

    // Repeat claim stays idempotent and keeps the preserved fallback lists intact.
    let repeat = sb.run_flea(&["--default", "--no-udiskie"], "");
    assert!(repeat.status.success());
    let repeat_out = String::from_utf8_lossy(&repeat.stdout);
    assert!(
        repeat_out.contains("inode/directory: already com.thisisgm.flea.desktop")
            && repeat_out.contains("x-scheme-handler/trash: already com.thisisgm.flea.desktop"),
        "{repeat_out}"
    );

    // Intervening user edits while Flea is default survive release.
    let edited = claimed_text.replace(
        "x-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;backup.desktop;",
        "x-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;edited.desktop;\nimage/png=backup.desktop",
    );
    fs::write(sb.path("config/mimeapps.list"), &edited).unwrap();

    let off = sb.run_flea(&["--default", "off", "--no-udiskie"], "");
    assert!(
        off.status.success(),
        "off failed: stdout={} stderr={}",
        String::from_utf8_lossy(&off.stdout),
        String::from_utf8_lossy(&off.stderr)
    );
    let after_off = fs::read_to_string(sb.path("config/mimeapps.list")).unwrap();
    assert!(
        after_off.contains("inode/directory=chosen.desktop;backup.desktop\n"),
        "{after_off}"
    );
    assert!(
        after_off.contains("x-scheme-handler/trash=chosen.desktop;edited.desktop\n"),
        "{after_off}"
    );
    assert!(after_off.contains("text/plain=backup.desktop\n"), "{after_off}");
    assert!(after_off.contains("image/png=backup.desktop\n"), "{after_off}");
    assert!(after_off.contains("[Added Associations]"), "{after_off}");
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(
        sb.query_default("x-scheme-handler/trash", ""),
        "chosen.desktop"
    );

    // Repeat off is a clean no-op leaving user choices intact.
    let off2 = sb.run_flea(&["--default", "off", "--no-udiskie"], "");
    assert!(off2.status.success());
    assert_eq!(
        fs::read_to_string(sb.path("config/mimeapps.list")).unwrap(),
        after_off
    );
    drop(sb);

    // Part 2: no explicit user entry before claim -> never pins system fallback folio.desktop.
    let sb_sys = RealXdgSandbox::new("no-system-pin");
    assert_eq!(sb_sys.query_default("inode/directory", ""), "folio.desktop");
    assert_eq!(
        sb_sys.query_default("x-scheme-handler/trash", ""),
        "folio.desktop"
    );
    assert!(sb_sys.run_flea(&["--default", "--no-udiskie"], "").status.success());
    let claimed_sys = fs::read_to_string(sb_sys.path("config/mimeapps.list")).unwrap();
    assert!(!claimed_sys.contains("folio.desktop"), "{claimed_sys}");
    assert!(sb_sys.run_flea(&["--default", "off", "--no-udiskie"], "").status.success());
    assert_eq!(sb_sys.query_default("inode/directory", ""), "folio.desktop");
    assert_eq!(
        sb_sys.query_default("x-scheme-handler/trash", ""),
        "folio.desktop"
    );
}
