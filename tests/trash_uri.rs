// Issue 1130: trash:/// CLI URI, desktop entry scheme handler, and --default claim/release.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

static PROC_LOCK: Mutex<()> = Mutex::new(());

struct Sandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let _lock = PROC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-trash-uri-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin",
            "home",
            "config/hypr",
            "data/applications",
            "sysdata/applications",
            "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "trash uri test\n").unwrap();
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nName=Flea\nExec=flea --gui %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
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
        // Stateful fake xdg-mime backed by XDG_CONFIG_HOME/mimeapps.list and XDG_DATA_DIRS/applications/mimeapps.list.
        script(
            &root,
            "xdg-mime",
            r#"python3 - "$@" <<'PY'
import os, pathlib, sys
args = sys.argv[1:]
cfg = pathlib.Path(os.environ["XDG_CONFIG_HOME"]) / "mimeapps.list"
sys_file = pathlib.Path(os.environ["XDG_DATA_DIRS"]) / "applications" / "mimeapps.list"
def read_map(path):
    if not path.is_file():
        return {}
    out, sec = {}, ""
    for line in path.read_text().splitlines():
        s = line.strip()
        if s.startswith("["):
            sec = s
        elif sec == "[Default Applications]" and "=" in s:
            k, v = s.split("=", 1)
            out[k.strip()] = v.strip()
    return out
if args[:2] == ["query", "default"] and len(args) == 3:
    mime = args[2]
    val = read_map(cfg).get(mime) or read_map(sys_file).get(mime, "")
    first = next((p.strip() for p in val.split(";") if p.strip()), "")
    if first:
        print(first)
    sys.exit(0)
if args[:1] == ["default"] and len(args) == 3:
    desktop, mime = args[1], args[2]
    lines = cfg.read_text().splitlines() if cfg.is_file() else ["[Default Applications]"]
    out, in_def, written = [], False, False
    for line in lines:
        s = line.strip()
        if s.startswith("["):
            if in_def and not written:
                out.append(f"{mime}={desktop}")
                written = True
            in_def = s == "[Default Applications]"
            out.append(line)
        elif in_def and s.startswith(f"{mime}="):
            out.append(f"{mime}={desktop}")
            written = True
        else:
            out.append(line)
    if not written:
        if not in_def and "[Default Applications]" not in lines:
            out.append("[Default Applications]")
        out.append(f"{mime}={desktop}")
    cfg.parent.mkdir(parents=True, exist_ok=True)
    cfg.write_text("\n".join(out) + "\n")
    sys.exit(0)
sys.exit(1)
PY
"#,
        );
        script(&root, "hyprctl", "exit 1\n");
        Self { root, _lock }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn run(&self, args: &[&str]) -> Output {
        let path = format!("{}:/usr/bin:/bin", self.path("bin").display());
        Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("sysdata"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", path)
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.join(".flea-test-sandbox").is_file()
                && self
                    .root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("flea-test-trash-uri-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

#[test]
fn desktop_entry_declares_trash_scheme_and_uri_exec() {
    let desktop = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/com.thisisgm.flea.desktop"),
    )
    .unwrap();
    let lines: Vec<&str> = desktop.lines().collect();
    assert!(lines.contains(&"Exec=flea --gui %u"), "{desktop}");
    assert!(
        lines.contains(&"MimeType=inode/directory;x-scheme-handler/trash;"),
        "{desktop}"
    );
}

#[test]
fn default_claims_and_releases_both_directory_and_trash_scheme() {
    let sandbox = Sandbox::new("default-roundtrip");
    let claim = sandbox.run(&["--default", "--no-udiskie"]);
    assert!(
        claim.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&claim.stdout),
        String::from_utf8_lossy(&claim.stderr)
    );
    let stdout = String::from_utf8_lossy(&claim.stdout);
    assert!(
        stdout.contains("inode/directory: com.thisisgm.flea.desktop, was folio.desktop"),
        "{stdout}"
    );
    assert!(
        stdout.contains("x-scheme-handler/trash: com.thisisgm.flea.desktop, was folio.desktop"),
        "{stdout}"
    );
    let mimeapps = fs::read_to_string(sandbox.path("config/mimeapps.list")).unwrap();
    assert!(
        mimeapps.contains("inode/directory=com.thisisgm.flea.desktop"),
        "{mimeapps}"
    );
    assert!(
        mimeapps.contains("x-scheme-handler/trash=com.thisisgm.flea.desktop"),
        "{mimeapps}"
    );

    let repeat = sandbox.run(&["--default", "--no-udiskie"]);
    assert!(repeat.status.success());
    let repeat_out = String::from_utf8_lossy(&repeat.stdout);
    assert!(
        repeat_out.contains("inode/directory: already com.thisisgm.flea.desktop"),
        "{repeat_out}"
    );
    assert!(
        repeat_out.contains("x-scheme-handler/trash: already com.thisisgm.flea.desktop"),
        "{repeat_out}"
    );

    let release = sandbox.run(&["--default", "off", "--no-udiskie"]);
    assert!(
        release.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&release.stdout),
        String::from_utf8_lossy(&release.stderr)
    );
    let release_out = String::from_utf8_lossy(&release.stdout);
    assert!(
        release_out.contains("inode/directory: now folio.desktop"),
        "{release_out}"
    );
    assert!(
        release_out.contains("x-scheme-handler/trash: now folio.desktop"),
        "{release_out}"
    );
    let after = fs::read_to_string(sandbox.path("config/mimeapps.list")).unwrap();
    assert!(!after.contains("com.thisisgm.flea.desktop"), "{after}");

    // Multi-handler list preserves the remaining handler for x-scheme-handler/trash on off.
    fs::write(
        sandbox.path("config/mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/trash=com.thisisgm.flea.desktop;other.desktop;\n",
    )
    .unwrap();
    let keep = sandbox.run(&["--default", "off", "--no-udiskie"]);
    assert!(keep.status.success());
    let kept = fs::read_to_string(sandbox.path("config/mimeapps.list")).unwrap();
    assert_eq!(
        kept,
        "[Default Applications]\nx-scheme-handler/trash=other.desktop\n"
    );
}

#[test]
fn select_and_print_target_refuse_trash_uris_and_keep_file_uris() {
    for args in [
        &["--select", "trash:///"][..],
        &["--print-target", "--select", "trash:///"][..],
        &["--print-target", "--select", "TRASH:///item.txt"][..],
        &["--print-target", "trash:///"][..],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    for uri in [
        "file:///tmp/a/My%20File",
        "file://localhost/tmp/a/My%20File",
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(["--print-target", "--select", uri])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{uri}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            "/tmp/a /tmp/a/My File\n",
            "{uri}"
        );
    }
}

#[test]
fn trash_subpath_uri_is_refused_cleanly() {
    for args in [
        &["trash:///foo"][..],
        &["--gui", "TRASH:///sub/file.txt"][..],
        &["--tui", "trash://host/foo"][..],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("trash:///"),
            "{args:?}: expected trash:/// guidance in stderr, got: {stderr}"
        );
    }
}

#[test]
fn unsupported_schemes_and_nonlocal_file_uris_are_refused_even_with_local_decoys() {
    let sandbox = Sandbox::new("uri-decoy");
    let cwd = sandbox.path("home");
    // Local decoy directories matching the buggy fallback paths (`smb:/host/share` and `remote/tmp/a`).
    fs::create_dir_all(cwd.join("smb:/host/share")).unwrap();
    fs::create_dir_all(cwd.join("remote/tmp/a")).unwrap();
    fs::create_dir_all(cwd.join("foo:bar")).unwrap();
    fs::write(cwd.join("remote/tmp/a/file.txt"), "decoy\n").unwrap();
    fs::write(cwd.join("foo:bar/item.txt"), "ok\n").unwrap();

    // Stub flea-gui so any erroneous launch records argv and exits 0 instead of refusing with 2.
    let marker = sandbox.path("gui-launched.txt");
    script(
        &sandbox.root,
        "flea-gui",
        &format!("printf '%s\\n' \"$@\" > '{}'\nexit 0\n", marker.display()),
    );
    let path_env = format!("{}:/usr/bin:/bin", sandbox.path("bin").display());
    let run_in_cwd = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(args)
            .current_dir(&cwd)
            .env_clear()
            .env("HOME", &cwd)
            .env("WAYLAND_DISPLAY", "decoy-test")
            .env("FLEA_FRONTEND", "gpui")
            .env("PATH", &path_env)
            .env("LC_ALL", "C")
            .output()
            .unwrap()
    };

    for args in [
        &["smb://host/share"][..],
        &["file://remote/tmp/a"][..],
        &["--select", "file://remote/tmp/a"][..],
        &["--print-target", "--select", "file://remote/tmp/a"][..],
        &["--print-target", "--select", "smb://host/share"][..],
    ] {
        let out = run_in_cwd(args);
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !marker.exists(),
            "{args:?}: launched flea-gui against decoy instead of refusing"
        );
    }

    // Ordinary local paths (including names with `:` that are not `<scheme>://`) still work.
    let local = run_in_cwd(&["--print-target", "--select", "foo:bar/item.txt"]);
    assert!(
        local.status.success(),
        "ordinary colon path failed: {}",
        String::from_utf8_lossy(&local.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&local.stdout),
        format!(
            "{} {}\n",
            cwd.join("foo:bar").display(),
            cwd.join("foo:bar/item.txt").display()
        )
    );
}
