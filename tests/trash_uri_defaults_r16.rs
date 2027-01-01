// Integration tests for release override detection, concurrent snapshot checks, and bounded resolver queries.
use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static REAL_MIME_R16_LOCK: Mutex<()> = Mutex::new(());

struct XdgSandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl XdgSandbox {
    fn new(tag: &str, with_rival_cache: bool) -> Self {
        let _lock = REAL_MIME_R16_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r16-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin", "home", "config/hypr", "sysconfig",
            "data/applications", "sysdata/applications", "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r16 test\n").unwrap();
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nType=Application\nName=Flea\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        ).unwrap();
        fs::write(
            root.join("sysdata/applications/folio.desktop"),
            "[Desktop Entry]\nType=Application\nName=Folio\nExec=/usr/bin/true %u\nMimeType=inode/directory;\n",
        ).unwrap();
        fs::write(
            root.join("sysdata/applications/mimeapps.list"),
            "[Default Applications]\ninode/directory=folio.desktop\n",
        ).unwrap();
        if with_rival_cache {
            fs::write(
                root.join("sysdata/applications/rival.desktop"),
                "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nMimeType=x-scheme-handler/trash;\n",
            ).unwrap();
            fs::write(
                root.join("sysdata/applications/mimeinfo.cache"),
                "[MIME Cache]\nx-scheme-handler/trash=rival.desktop;com.thisisgm.flea.desktop;\n",
            ).unwrap();
        }
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        ).unwrap();
        flea::executable_file::write(&root.join("bin/hyprctl"), b"#!/bin/sh\nexit 1\n", 0o700).unwrap();
        Self { root, _lock }
    }

    fn path(&self, rel: &str) -> PathBuf { self.root.join(rel) }

    fn xdg_cmd(&self, program: &str, args: &[&str], config_dirs: Option<&Path>, menu_prefix: &str) -> Command {
        let inherited = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
        let mut cmd = Command::new(program);
        cmd.args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_CONFIG_DIRS", config_dirs.unwrap_or(&self.path("sysconfig")))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", format!("{}:{inherited}", self.path("bin").display()))
            .env("LC_ALL", "C");
        if !menu_prefix.is_empty() { cmd.env("XDG_MENU_PREFIX", menu_prefix); }
        cmd
    }

    fn write_file(&self, rel: &str, body: &str) -> PathBuf {
        let p = self.path(rel);
        if let Some(parent) = p.parent() { fs::create_dir_all(parent).unwrap(); }
        fs::write(&p, body).unwrap();
        p
    }

    fn run_bounded(&self, args: &[&str], timeout: Duration) -> (Output, Duration) {
        let child = self.xdg_cmd(env!("CARGO_BIN_EXE_flea"), args, None, "")
            .stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn().unwrap();
        let started = Instant::now();
        let out = flea::child_output::capture_output(child, started + timeout, [64 * 1024, 64 * 1024])
            .unwrap_or_else(|e| panic!("flea {args:?} hung/failed ({e}) after {:?}", started.elapsed()));
        (out, started.elapsed())
    }

    fn run_flea(&self, args: &[&str], config_dirs: Option<&Path>, menu_prefix: &str) -> Output {
        self.xdg_cmd(env!("CARGO_BIN_EXE_flea"), args, config_dirs, menu_prefix).output().unwrap()
    }

    fn query_default(&self, mime: &str, config_dirs: Option<&Path>, menu_prefix: &str) -> String {
        let out = self.xdg_cmd("xdg-mime", &["query", "default", mime], config_dirs, menu_prefix).output().unwrap();
        assert!(out.status.success(), "xdg-mime query failed: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

impl Drop for XdgSandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self.root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flea-test-mime-r16-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn find_real_xdg_mime() -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
    std::env::split_paths(&path)
        .map(|d| d.join("xdg-mime"))
        .find(|p| p.is_file())
        .expect("real xdg-mime must be installed")
}

#[test]
fn medium1_menu_prefix_with_slash_and_defaults_list_edge_lines_refuse() {
    let cases = [
        ("menu-prefix-slash", "data/applications/menus/gnome-defaults.list", "menus/gnome-",
         "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n", "gnome-defaults.list"),
        ("defaults-extra-equals", "data/applications/defaults.list", "",
         "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop=garbage\n", "defaults.list"),
        ("defaults-shell-escape", "data/applications/defaults.list", "",
         "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\\c;rival.desktop\n", "defaults.list"),
    ];
    for (tag, rel, prefix, body, expected_name) in cases {
        let sb = XdgSandbox::new(tag, true);
        assert_eq!(sb.query_default("x-scheme-handler/trash", None, prefix), "rival.desktop", "{tag} control");
        sb.write_file(rel, body);
        let queried = sb.query_default("x-scheme-handler/trash", None, prefix);
        if tag == "defaults-shell-escape" && queried == "com.thisisgm.flea.desktop\\c" { continue; }
        assert_eq!(queried, "com.thisisgm.flea.desktop", "{tag} query");
        let off = sb.run_flea(&["--default", "off", "--no-udiskie"], None, prefix);
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert_eq!(off.status.code(), Some(1), "{tag}: must refuse: {stderr}");
        assert!(stderr.contains(expected_name), "{tag}: {stderr}");
    }
}

#[test]
fn unsafe_menu_prefix_refuses_before_write_or_spawn() {
    let real_xdg = find_real_xdg_mime();
    let seeded = "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n";
    for (tag, prefix, seed_rival_escape) in [("escape-rival", "../escape-", true), ("absolute-absent", "/abs/prefix-", false)] {
        let sb = XdgSandbox::new(tag, false);
        fs::remove_file(sb.path("sysdata/applications/mimeapps.list")).unwrap();
        sb.write_file("sysdata/applications/rival.desktop", "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nMimeType=inode/directory;x-scheme-handler/trash;\n");
        sb.write_file("data/applications/mimeinfo.cache", "[MIME Cache]\ninode/directory=com.thisisgm.flea.desktop;\nx-scheme-handler/trash=com.thisisgm.flea.desktop;\n");
        if seed_rival_escape {
            assert_eq!(sb.query_default("inode/directory", None, ""), "com.thisisgm.flea.desktop");
            assert_eq!(sb.query_default("x-scheme-handler/trash", None, ""), "com.thisisgm.flea.desktop");
            sb.write_file("data/escape-defaults.list", "[Default Applications]\ninode/directory=rival.desktop\nx-scheme-handler/trash=rival.desktop\n");
            assert_eq!(sb.query_default("inode/directory", None, prefix), "rival.desktop");
            assert_eq!(sb.query_default("x-scheme-handler/trash", None, prefix), "rival.desktop");
        }
        let mimeapps = sb.write_file("config/mimeapps.list", seeded);
        let calls_log = sb.path("xdg-mime.calls");
        let spy = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n", calls_log.display(), real_xdg.display());
        flea::executable_file::write(&sb.path("bin/xdg-mime"), spy.as_bytes(), 0o700).unwrap();

        let off = sb.run_flea(&["--default", "off", "--no-udiskie"], None, prefix);
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert_eq!(off.status.code(), Some(1), "{tag}: must refuse unsafe prefix: {stderr}");
        assert!(stderr.contains("XDG_MENU_PREFIX") && stderr.contains(prefix), "{tag}: {stderr}");
        assert_eq!(fs::read_to_string(&mimeapps).unwrap(), seeded, "{tag}: user mimeapps must stay untouched");
        assert!(!calls_log.exists(), "{tag}: xdg-mime must not be spawned");
    }
}

#[test]
fn medium2_hardlinked_relative_symlinks_to_distinct_files_refuse() {
    let sb = XdgSandbox::new("hardlink-rel-symlink", true);
    fs::write(sb.path("config/local"), "[Default Applications]\n").unwrap();
    fs::write(
        sb.path("sysconfig/local"),
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
    ).unwrap();
    let user_link = sb.path("config/mimeapps.list");
    let sys_link = sb.path("sysconfig/mimeapps.list");
    symlink(Path::new("local"), &user_link).unwrap();
    fs::hard_link(&user_link, &sys_link).unwrap();

    let u_lmeta = fs::symlink_metadata(&user_link).unwrap();
    let s_lmeta = fs::symlink_metadata(&sys_link).unwrap();
    assert!(u_lmeta.file_type().is_symlink() && s_lmeta.file_type().is_symlink());
    assert_eq!((u_lmeta.dev(), u_lmeta.ino()), (s_lmeta.dev(), s_lmeta.ino()));
    let u_meta = fs::metadata(&user_link).unwrap();
    let s_meta = fs::metadata(&sys_link).unwrap();
    assert_ne!((u_meta.dev(), u_meta.ino()), (s_meta.dev(), s_meta.ino()));

    assert_eq!(sb.query_default("x-scheme-handler/trash", None, ""), "com.thisisgm.flea.desktop");
    let off = sb.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let stderr = String::from_utf8_lossy(&off.stderr);
    assert_eq!(off.status.code(), Some(1), "must refuse hard-linked relative symlink override: {stderr}");
    assert!(stderr.contains(&sys_link.display().to_string()), "{stderr}");
    assert!(stderr.contains("defines it in [Default Applications]"), "{stderr}");
}

#[test]
fn medium3_concurrent_mimeapps_edit_during_release_readback_refuses() {
    let real_xdg = find_real_xdg_mime();
    let concurrent_body =
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop\ntext/plain=concurrent.desktop\n";
    for (tag, seed_prior) in [("present-edit", true), ("absent-create", false)] {
        let sb = XdgSandbox::new(tag, true);
        let mimeapps = sb.path("config/mimeapps.list");
        if seed_prior {
            fs::write(
                &mimeapps,
                "[Default Applications]\ninode/directory=com.thisisgm.flea.desktop\nx-scheme-handler/trash=com.thisisgm.flea.desktop\n",
            ).unwrap();
        }
        let wrapper = format!(
            "#!/bin/sh\nif [ \"$1\" = query ] && [ \"$2\" = default ] && [ \"$3\" = x-scheme-handler/trash ]; then\n  tmp=\"$XDG_CONFIG_HOME/mimeapps.list.race\"\n  printf '%s' '{concurrent_body}' > \"$tmp\"\n  mv \"$tmp\" \"$XDG_CONFIG_HOME/mimeapps.list\"\nfi\nexec '{}' \"$@\"\n",
            real_xdg.display()
        );
        flea::executable_file::write(&sb.path("bin/xdg-mime"), wrapper.as_bytes(), 0o700).unwrap();

        let off = sb.run_flea(&["--default", "off", "--no-udiskie"], None, "");
        let stdout = String::from_utf8_lossy(&off.stdout);
        let stderr = String::from_utf8_lossy(&off.stderr);
        assert_eq!(off.status.code(), Some(1), "{tag}: must refuse concurrent edit: stdout={stdout} stderr={stderr}");
        assert!(stderr.contains("replaced or modified concurrently; left untouched"), "{tag}: {stderr}");
        assert_eq!(fs::read_to_string(&mimeapps).unwrap(), concurrent_body, "{tag}: concurrent edit must survive");
    }
}

#[test]
fn medium4_competing_initial_preference_and_stale_cache_report_honest_fallback() {
    // Case A: competing trash handler where Flea has higher InitialPreference, plus surviving explicit tail.
    let sb_pref = XdgSandbox::new("init-pref", false);
    fs::write(
        sb_pref.path("data/applications/com.thisisgm.flea.desktop"),
        "[Desktop Entry]\nType=Application\nName=Flea\nExec=/usr/bin/true %u\nInitialPreference=10\nMimeType=inode/directory;x-scheme-handler/trash;\n",
    ).unwrap();
    fs::write(
        sb_pref.path("sysdata/applications/rival.desktop"),
        "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nInitialPreference=5\nMimeType=x-scheme-handler/trash;\n",
    ).unwrap();
    assert_eq!(sb_pref.query_default("x-scheme-handler/trash", None, ""), "com.thisisgm.flea.desktop");
    let pref_mimeapps = sb_pref.path("config/mimeapps.list");
    fs::write(
        &pref_mimeapps,
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;missing.desktop;\n",
    ).unwrap();
    let off_pref = sb_pref.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let out_pref = String::from_utf8_lossy(&off_pref.stdout);
    let err_pref = String::from_utf8_lossy(&off_pref.stderr);
    assert!(off_pref.status.success(), "pref off failed: stdout={out_pref} stderr={err_pref}");
    let kept = fs::read_to_string(&pref_mimeapps).unwrap();
    assert!(kept.contains("x-scheme-handler/trash=missing.desktop") && !kept.contains("com.thisisgm.flea.desktop"), "{kept}");
    assert!(
        out_pref.contains("x-scheme-handler/trash: Flea's entry removed from ")
            && out_pref.contains("; xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default"),
        "{out_pref}"
    );
    assert!(!out_pref.contains("only installed") && !out_pref.contains("no explicit default remains") && err_pref.is_empty(), "out={out_pref} err={err_pref}");
    let off_pref2 = sb_pref.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let out_pref2 = String::from_utf8_lossy(&off_pref2.stdout);
    let err_pref2 = String::from_utf8_lossy(&off_pref2.stderr);
    assert!(off_pref2.status.success(), "pref repeat failed: stdout={out_pref2} stderr={err_pref2}");
    assert_eq!(fs::read_to_string(&pref_mimeapps).unwrap(), kept);
    assert!(
        out_pref2.contains("does not name com.thisisgm.flea.desktop (xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default)")
            && !out_pref2.contains("no explicit default;") && err_pref2.is_empty(),
        "out={out_pref2} err={err_pref2}"
    );
    drop(sb_pref);

    // Case B: stale mimeinfo.cache naming Flea with only rival installed.
    let sb_stale = XdgSandbox::new("stale-cache", false);
    fs::remove_file(sb_stale.path("data/applications/com.thisisgm.flea.desktop")).unwrap();
    fs::write(
        sb_stale.path("sysdata/applications/rival.desktop"),
        "[Desktop Entry]\nType=Application\nName=Rival\nExec=/usr/bin/true %u\nMimeType=x-scheme-handler/trash;\n",
    ).unwrap();
    fs::write(
        sb_stale.path("sysdata/applications/mimeinfo.cache"),
        "[MIME Cache]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;rival.desktop;\n",
    ).unwrap();
    assert_eq!(sb_stale.query_default("x-scheme-handler/trash", None, ""), "com.thisisgm.flea.desktop");
    let stale_mimeapps = sb_stale.path("config/mimeapps.list");
    fs::write(&stale_mimeapps, "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;missing.desktop;\n").unwrap();
    let off_stale = sb_stale.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let out_stale = String::from_utf8_lossy(&off_stale.stdout);
    let err_stale = String::from_utf8_lossy(&off_stale.stderr);
    assert!(off_stale.status.success(), "stale off failed: stdout={out_stale} stderr={err_stale}");
    let stale_kept = fs::read_to_string(&stale_mimeapps).unwrap();
    assert!(stale_kept.contains("x-scheme-handler/trash=missing.desktop") && !stale_kept.contains("com.thisisgm.flea.desktop"), "{stale_kept}");
    assert!(out_stale.contains("xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default") && !out_stale.contains("no explicit default remains"), "{out_stale}");
    assert!(err_stale.is_empty(), "{err_stale}");

    let off_repeat = sb_stale.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let out_repeat = String::from_utf8_lossy(&off_repeat.stdout);
    let err_repeat = String::from_utf8_lossy(&off_repeat.stderr);
    assert!(off_repeat.status.success(), "stale repeat failed: stdout={out_repeat} stderr={err_repeat}");
    assert!(
        out_repeat.contains("(xdg-mime still returns com.thisisgm.flea.desktop with no explicit Flea default)") && !out_repeat.contains("only installed"),
        "{out_repeat}"
    );
    assert!(err_repeat.is_empty(), "{err_repeat}");
}

#[test]
fn medium5_unfed_fifo_resolver_inputs_refuse_fast_without_hanging() {
    for (tag, rel) in [("fifo-defaults-list", "data/applications/defaults.list"), ("fifo-mimeinfo-cache", "data/applications/mimeinfo.cache")] {
        let sb = XdgSandbox::new(tag, false);
        let fifo = sb.path(rel);
        assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success(), "{tag}: mkfifo failed");
        let (out, elapsed) = sb.run_bounded(&["--default", "off", "--no-udiskie"], Duration::from_secs(2));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(elapsed < Duration::from_secs(2), "{tag}: took {elapsed:?}");
        assert_eq!(out.status.code(), Some(1), "{tag}: must refuse FIFO: {stderr}");
        assert!(stderr.contains(&fifo.display().to_string()) && stderr.contains("could not be verified"), "{tag}: {stderr}");
    }
}

#[test]
fn stderr_only_descendant_sleeper_and_diagnostics_are_bounded() {
    let real_xdg = find_real_xdg_mime();
    let sb = XdgSandbox::new("stderr-sleeper", true);
    let pid_file = sb.path("sleeper.pid");
    let wrapper = format!(
        "#!/bin/sh\nif [ \"$1\" = query ] && [ \"$2\" = default ] && [ \"$3\" = x-scheme-handler/trash ]; then\n  sleep 60 >/dev/null &\n  printf '%s\\n' \"$!\" > '{}'\nfi\nexec '{}' \"$@\"\n",
        pid_file.display(), real_xdg.display()
    );
    flea::executable_file::write(&sb.path("bin/xdg-mime"), wrapper.as_bytes(), 0o700).unwrap();
    let (out, _) = sb.run_bounded(&["--default", "off", "--no-udiskie"], Duration::from_secs(14));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(4), "must time out cleanly: {stderr}");
    assert!(stderr.contains("xdg-mime query default x-scheme-handler/trash timed out"), "{stderr}");
    let sleeper_pid = fs::read_to_string(&pid_file).unwrap();
    let proc_path = Path::new("/proc").join(sleeper_pid.trim());
    let wait = Instant::now();
    while proc_path.exists() && wait.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!proc_path.exists(), "stderr-only sleeper {sleeper_pid} stayed alive");
    drop(sb);

    // Bounded capture also forwards xdg-mime stderr diagnostics cleanly on failure.
    let sb_diag = XdgSandbox::new("stderr-diag", true);
    let diag = format!("#!/bin/sh\nif [ \"$3\" = x-scheme-handler/trash ]; then\n  printf 'xdg-mime diag line\\n' >&2\n  exit 2\nfi\nexec '{}' \"$@\"\n", real_xdg.display());
    flea::executable_file::write(&sb_diag.path("bin/xdg-mime"), diag.as_bytes(), 0o700).unwrap();
    let off = sb_diag.run_flea(&["--default", "off", "--no-udiskie"], None, "");
    let diag_err = String::from_utf8_lossy(&off.stderr);
    assert_eq!(off.status.code(), Some(4), "{diag_err}");
    assert!(diag_err.contains("xdg-mime diag line") && diag_err.contains("exit status 2"), "{diag_err}");
}

#[test]
fn partial_portal_cleanup_emits_report_and_restart_guidance_while_zero_file_failure_skips_restart() {
    let sb = XdgSandbox::new("partial-portal", false);
    let claimed = "[preferred]\ndefault=hyprland;gtk\n# flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let restored = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=folio;gtk\n";
    let desktop = sb.write_file("config/xdg-desktop-portal/hyprland-portals.conf", claimed);
    fs::create_dir_all(sb.path("config/xdg-desktop-portal/portals.conf")).unwrap();

    let partial = sb.run_flea(&["--picker", "off"], None, "");
    let p_out = String::from_utf8_lossy(&partial.stdout);
    let p_err = String::from_utf8_lossy(&partial.stderr);
    assert_eq!(partial.status.code(), Some(1), "stdout={p_out}\nstderr={p_err}");
    assert_eq!(fs::read_to_string(&desktop).unwrap(), restored);
    assert!(p_out.contains("folio;gtk put back in") && p_out.contains("hyprland-portals.conf"), "{p_out}");
    assert!(p_out.contains("xdg-desktop-portal reads this at startup"), "{p_out}");
    assert!(p_err.contains("portals.conf") && p_err.contains("item is a folder"), "{p_err}");

    fs::remove_file(&desktop).unwrap();
    let zero = sb.run_flea(&["--picker", "off"], None, "");
    let z_out = String::from_utf8_lossy(&zero.stdout);
    let z_err = String::from_utf8_lossy(&zero.stderr);
    assert_eq!(zero.status.code(), Some(1), "stdout={z_out}\nstderr={z_err}");
    assert!(!z_out.contains("xdg-desktop-portal reads this at startup"), "{z_out}");
    assert!(z_err.contains("portals.conf") && z_err.contains("item is a folder"), "{z_err}");
}
