// Issue 1130 R11: reject indented section headers across staging/rollback and malformed prior values.
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static REAL_MIME_R11_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str, sys_mimeapps: &str) -> Self {
        let _lock = REAL_MIME_R11_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r11-{tag}-{}-{nonce}",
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
        fs::write(root.join(".flea-test-sandbox"), "mime r11 test\n").unwrap();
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
        fs::write(root.join("sysdata/applications/mimeapps.list"), sys_mimeapps).unwrap();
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
                    .is_some_and(|n| n.starts_with("flea-test-mime-r11-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

const SYS_BOTH_FOLIO: &str = "[Default Applications]\ninode/directory=folio.desktop\nx-scheme-handler/trash=folio.desktop\n";
const SYS_DIR_FLEA: &str = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=folio.desktop\n";
const SYS_TRASH_FLEA: &str = "[Default Applications]\ninode/directory=folio.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";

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

fn run_indented_header_swap_case(
    tag: &str,
    sys_mimeapps: &str,
    seed: Option<&str>,
    arm_on_mime: &str,
    replacement: &str,
    expect_dir: &str,
    expect_trash: &str,
) {
    let real = real_xdg_mime();
    let sb = XdgSandbox::new(tag, sys_mimeapps);
    let target = sb.path("config/mimeapps.list");
    let editor_tmp = sb.path("config/mimeapps.list.editor");
    let repl_src = sb.path("config/replacement.body");
    let armed = sb.path("armed");
    let fired = sb.path("fired");
    let ino_log = sb.path("editor.ino");

    // Verify real xdg-mime effective answers on the replacement body before seeding.
    fs::write(&target, replacement).unwrap();
    assert_eq!(sb.query_default("inode/directory", ""), expect_dir, "{tag}");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), expect_trash, "{tag}");
    assert_eq!(sb.query_default("text/plain", ""), "backup.desktop", "{tag}");
    fs::remove_file(&target).unwrap();

    if let Some(seed_body) = seed {
        fs::write(&target, seed_body).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
    }
    fs::write(&repl_src, replacement).unwrap();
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

    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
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
    assert_eq!(sb.query_default("text/plain", ""), "backup.desktop", "{tag}");
}

#[test]
fn indented_section_header_rejects_surgical_rollback_and_upfront_prior() {
    let present_seed =
        "[Default Applications]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    let cases = [
        (
            "one-key-repair-dir-flea",
            SYS_DIR_FLEA,
            None,
            "x-scheme-handler/trash",
            "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n [Added Associations]\ninode/directory=backup.desktop\ntext/plain=backup.desktop\n",
            "backup.desktop",
            "com.thisisgm.flea.desktop",
        ),
        (
            "one-key-repair-trash-flea",
            SYS_TRASH_FLEA,
            None,
            "inode/directory",
            "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\n [Added Associations]\nx-scheme-handler/trash=backup.desktop\ntext/plain=backup.desktop\n",
            "com.thisisgm.flea.desktop",
            "backup.desktop",
        ),
        (
            "hidden-duplicate-absent",
            SYS_BOTH_FOLIO,
            None,
            "x-scheme-handler/trash",
            "[Default Applications]\n [Added Associations]\ninode/directory=backup.desktop\n[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=backup.desktop\n",
            "backup.desktop",
            "com.thisisgm.flea.desktop",
        ),
        (
            "hidden-duplicate-present",
            SYS_BOTH_FOLIO,
            Some(present_seed),
            "x-scheme-handler/trash",
            "[Default Applications]\n [Added Associations]\ninode/directory=backup.desktop\n[Default Applications]\ninode/directory=com.thisisgm.flea.desktop;chosen.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;chosen.desktop;\ntext/plain=backup.desktop\n",
            "backup.desktop",
            "com.thisisgm.flea.desktop",
        ),
    ];
    for (tag, sys, seed, arm, repl, expect_dir, expect_trash) in cases {
        run_indented_header_swap_case(tag, sys, seed, arm, repl, expect_dir, expect_trash);
    }

    // Upfront refusal in validate_prior_keys when live mimeapps.list has an indented section header.
    let sb = XdgSandbox::new("upfront-indented-header", SYS_BOTH_FOLIO);
    let target = sb.path("config/mimeapps.list");
    let seed = "[Default Applications]\n [Added Associations]\ninode/directory=chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";
    fs::write(&target, seed).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
    let before = fs::metadata(&target).unwrap();
    let out = sb.run_flea_umask_022(&["--default", "--no-udiskie"], "");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "indented header prior must refuse: {stderr}");
    assert!(stderr.contains("indented section header"), "{stderr}");
    let after = fs::metadata(&target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), seed);
    assert_eq!(after.ino(), before.ino());
    assert_eq!(after.permissions().mode() & 0o777, 0o600);
    assert_eq!(sb.query_default("inode/directory", ""), "chosen.desktop");
    assert_eq!(sb.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
}

#[test]
fn padded_prior_claimed_value_refuses_upfront_and_unpadded_control_rolls_back() {
    let real = real_xdg_mime();
    let padded_seed =
        "[Default Applications]\ninode/directory= chosen.desktop\nx-scheme-handler/trash=chosen.desktop\n";

    // Case 1: padded prior + Hyprland Trash override + unrelated text/plain edit attempt.
    {
        let sb_ov = XdgSandbox::new("padded-prior-override", SYS_BOTH_FOLIO);
        let target_ov = sb_ov.path("config/mimeapps.list");
        let setter_called = sb_ov.path("setter.called");
        let edit_fired = sb_ov.path("edit.fired");
        fs::write(&target_ov, padded_seed).unwrap();
        fs::set_permissions(&target_ov, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(
            sb_ov.path("config/hyprland-mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
        )
        .unwrap();
        let before_ov = fs::metadata(&target_ov).unwrap();
        assert_eq!(sb_ov.query_default("inode/directory", ""), "folio.desktop");
        assert_eq!(sb_ov.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
        write_script(
            &sb_ov.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ]; then\n  : > '{called}'\n  '{real}' \"$@\" || exit 8\n  exit 0\nfi\nif [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ -f '{called}' ] && [ ! -f '{fired}' ]; then\n  printf 'text/plain=backup.desktop\\n' >> '{target}'\n  : > '{fired}'\nfi\nexec '{real}' \"$@\"\n",
                called = setter_called.display(),
                fired = edit_fired.display(),
                target = target_ov.display(),
            ),
        );
        let out_ov = sb_ov.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr_ov = String::from_utf8_lossy(&out_ov.stderr);
        assert!(!out_ov.status.success(), "padded prior must refuse: {stderr_ov}");
        assert!(stderr_ov.contains("inode/directory"), "{stderr_ov}");
        assert!(!setter_called.exists(), "must refuse before running xdg-mime default");
        assert!(!edit_fired.exists(), "must refuse before publish/readback");
        let after_ov = fs::metadata(&target_ov).unwrap();
        assert_eq!(fs::read_to_string(&target_ov).unwrap(), padded_seed);
        assert_eq!(after_ov.ino(), before_ov.ino());
        assert_eq!(after_ov.permissions().mode() & 0o777, 0o600);
        assert_eq!(sb_ov.query_default("inode/directory", ""), "folio.desktop");
        assert_eq!(sb_ov.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
    }

    // Case 2: claim + --default off control on padded prior (no override).
    {
        let sb_ctl = XdgSandbox::new("padded-prior-off-control", SYS_BOTH_FOLIO);
        let target_ctl = sb_ctl.path("config/mimeapps.list");
        fs::write(&target_ctl, padded_seed).unwrap();
        fs::set_permissions(&target_ctl, fs::Permissions::from_mode(0o600)).unwrap();
        let before_ctl = fs::metadata(&target_ctl).unwrap();
        assert_eq!(sb_ctl.query_default("inode/directory", ""), "folio.desktop");
        let claim_ctl = sb_ctl.run_flea_umask_022(&["--default", "--no-udiskie"], "");
        let stderr_ctl = String::from_utf8_lossy(&claim_ctl.stderr);
        assert!(!claim_ctl.status.success(), "padded prior claim must refuse: {stderr_ctl}");
        assert!(stderr_ctl.contains("inode/directory"), "{stderr_ctl}");
        let after_ctl = fs::metadata(&target_ctl).unwrap();
        assert_eq!(fs::read_to_string(&target_ctl).unwrap(), padded_seed);
        assert_eq!(after_ctl.ino(), before_ctl.ino());
        assert_eq!(after_ctl.permissions().mode() & 0o777, 0o600);
        assert_eq!(sb_ctl.query_default("inode/directory", ""), "folio.desktop");
        assert_eq!(sb_ctl.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
        let off_ctl = sb_ctl.run_flea_umask_022(&["--default", "off", "--no-udiskie"], "");
        assert!(off_ctl.status.success(), "off on untouched padded prior should be a no-op");
        assert_eq!(fs::read_to_string(&target_ctl).unwrap(), padded_seed);
        assert_eq!(sb_ctl.query_default("inode/directory", ""), "folio.desktop");
    }

    // Case 3: valid unpadded multi-handler prior with Hyprland override + concurrent text/plain edit.
    {
        let sb_ok = XdgSandbox::new("unpadded-valid-rollback", SYS_BOTH_FOLIO);
        let target_ok = sb_ok.path("config/mimeapps.list");
        let armed_ok = sb_ok.path("armed");
        let fired_ok = sb_ok.path("fired");
        let valid_seed = "[Default Applications]\ninode/directory=chosen.desktop;backup.desktop;\nx-scheme-handler/trash=chosen.desktop;\n";
        fs::write(&target_ok, valid_seed).unwrap();
        fs::set_permissions(&target_ok, fs::Permissions::from_mode(0o600)).unwrap();
        fs::write(
            sb_ok.path("config/hyprland-mimeapps.list"),
            "[Default Applications]\nx-scheme-handler/trash=backup.desktop\n",
        )
        .unwrap();
        write_script(
            &sb_ok.root,
            "xdg-mime",
            &format!(
                "if [ \"$1\" = \"default\" ] && [ \"$3\" = \"x-scheme-handler/trash\" ]; then\n  '{real}' \"$@\" || exit 8\n  : > '{armed}'\n  exit 0\nfi\nif [ \"$1\" = \"query\" ] && [ \"$2\" = \"default\" ] && [ \"$3\" = \"inode/directory\" ] && [ -f '{armed}' ]; then\n  rm -f '{armed}'\n  printf 'text/plain=backup.desktop\\n' >> '{target}'\n  : > '{fired}'\nfi\nexec '{real}' \"$@\"\n",
                armed = armed_ok.display(),
                target = target_ok.display(),
                fired = fired_ok.display(),
            ),
        );
        let out_ok = sb_ok.run_flea_umask_022(&["--default", "--no-udiskie"], "Hyprland");
        let stderr_ok = String::from_utf8_lossy(&out_ok.stderr);
        assert!(!out_ok.status.success(), "Hyprland override must fail claim");
        assert!(fired_ok.is_file(), "concurrent text/plain edit hook must have fired");
        assert!(!stderr_ok.contains("rollback of"), "surgical rollback must succeed: {stderr_ok}");
        let body_ok = fs::read_to_string(&target_ok).unwrap();
        assert!(body_ok.contains("inode/directory=chosen.desktop;backup.desktop\n"), "{body_ok}");
        assert!(body_ok.contains("x-scheme-handler/trash=chosen.desktop\n"), "{body_ok}");
        assert!(body_ok.contains("text/plain=backup.desktop\n"), "{body_ok}");
        assert!(!body_ok.contains("com.thisisgm.flea.desktop"), "{body_ok}");
        assert_eq!(fs::metadata(&target_ok).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(sb_ok.query_default("inode/directory", ""), "chosen.desktop");
        assert_eq!(sb_ok.query_default("x-scheme-handler/trash", ""), "chosen.desktop");
        assert_eq!(sb_ok.query_default("text/plain", ""), "backup.desktop");
    }
}
