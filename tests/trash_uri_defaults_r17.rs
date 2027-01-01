// Integration test for combined --default off stdout reservation under oversized udiskie cmdlines.
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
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
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-mime-r17-{tag}-{}-{nonce}",
            std::process::id()
        ));
        for dir in [
            "bin", "home", "config/hypr", "config/xdg-desktop-portal",
            "data/applications", "state",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join(".flea-test-sandbox"), "mime r17 test\n").unwrap();
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nName=Flea\nExec=flea --gui %u\nMimeType=inode/directory;x-scheme-handler/trash;\n",
        ).unwrap();
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        ).unwrap();
        script(
            &root,
            "xdg-mime",
            concat!(
                "file=\"$XDG_CONFIG_HOME/mimeapps.list\"\n",
                "nl='\n'\n",
                "case \"$1\" in\n",
                "  query)\n",
                "    [ -f \"$file\" ] || exit 0\n",
                "    while IFS== read -r k v; do\n",
                "      if [ \"$k\" = \"$3\" ]; then printf '%s\\n' \"${v%%;*}\"; exit 0; fi\n",
                "    done < \"$file\"\n",
                "    ;;\n",
                "  default)\n",
                "    out=\"[Default Applications]$nl\"\n",
                "    if [ -f \"$file\" ]; then\n",
                "      while IFS= read -r line; do\n",
                "        case \"$line\" in '[Default Applications]'|\"$3=\"*) ;; *) out=\"$out$line$nl\" ;; esac\n",
                "      done < \"$file\"\n",
                "    fi\n",
                "    printf '%s%s=%s\\n' \"$out\" \"$3\" \"$2\" > \"$file\"\n",
                "    ;;\n",
                "  *) exit 1 ;;\n",
                "esac\n",
            ),
        );
        script(&root, "hyprctl", "exit 1\n");
        Self { root, _lock }
    }

    fn path(&self, rel: &str) -> PathBuf { self.root.join(rel) }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_flea"))
            .args(args)
            .env_clear()
            .env("HOME", self.path("home"))
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_DATA_DIRS", self.path("missing"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("OMARCHY_PATH", self.path("missing"))
            .env("PATH", self.path("bin"))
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
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("flea-test-mime-r17-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

struct RunningUdiskie(Option<Child>);

impl Drop for RunningUdiskie {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_udiskie(sandbox: &Sandbox, args: &[&str]) -> RunningUdiskie {
    script(&sandbox.root, "udiskie", "printf 'ready\\n'\nread -r _\n");
    let child = Command::new(sandbox.path("bin/udiskie"))
        .args(args)
        .env_clear()
        .env("HOME", sandbox.path("home"))
        .env("XDG_CONFIG_HOME", sandbox.path("config"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut guard = RunningUdiskie(Some(child));
    let stdout = guard.0.as_mut().unwrap().stdout.take().unwrap();
    let mut ready = String::new();
    BufReader::new(stdout).read_line(&mut ready).unwrap();
    assert_eq!(ready, "ready\n", "fake udiskie did not become ready");
    guard
}

#[test]
fn combined_default_off_with_oversized_udiskie_preserves_partial_portal_report_and_restart_guidance() {
    let sb = Sandbox::new("combined-off-portal-reserve");
    let many_args = vec!["--automount"; 1400];
    let running = spawn_udiskie(&sb, &many_args);

    let seeded = sb.run(&["--udiskie"]);
    assert!(
        seeded.status.success(),
        "seed --udiskie failed: stdout={} stderr={}",
        String::from_utf8_lossy(&seeded.stdout),
        String::from_utf8_lossy(&seeded.stderr)
    );
    let udiskie_cfg = sb.path("config/udiskie/config.yml");
    assert_eq!(fs::read_to_string(&udiskie_cfg).unwrap(), flea::udiskierule::rule_text());

    let claimed = "[preferred]\ndefault=hyprland;gtk\n# flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n";
    let restored = "[preferred]\ndefault=hyprland;gtk\norg.freedesktop.impl.portal.FileChooser=folio;gtk\n";
    let desktop = sb.path("config/xdg-desktop-portal/hyprland-portals.conf");
    fs::write(&desktop, claimed).unwrap();
    fs::create_dir_all(sb.path("config/xdg-desktop-portal/portals.conf")).unwrap();

    let off = sb.run(&["--default", "off"]);
    drop(running);

    let stdout = String::from_utf8_lossy(&off.stdout);
    let stderr = String::from_utf8_lossy(&off.stderr);
    assert_eq!(off.status.code(), Some(1), "stdout={stdout}\nstderr={stderr}");
    assert_eq!(fs::read_to_string(&desktop).unwrap(), restored);
    assert!(!udiskie_cfg.exists(), "owned udiskie rule should be removed");
    assert!(stderr.contains("portals.conf") && stderr.contains("item is a folder"), "{stderr}");
    assert!(off.stdout.len() <= 16 * 1024, "stdout len={}", off.stdout.len());
    let udiskie_pos = stdout.find("udiskie:").expect("udiskie line on stdout");
    let restored_pos = stdout
        .find("folio;gtk put back in")
        .expect("partial portal report on stdout");
    let file_pos = stdout
        .find("hyprland-portals.conf")
        .expect("restored portal filename on stdout");
    let restart_pos = stdout
        .find("xdg-desktop-portal reads this at startup")
        .expect("xdg-desktop-portal restart guidance on stdout");
    assert!(
        udiskie_pos < restored_pos && restored_pos < file_pos && file_pos < restart_pos,
        "{stdout}"
    );
}
