// Issue 694: the default file manager and udiskie's passphrase prompt are independent choices.
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

// Serialize tests so parallel forks never inherit script write fds (ETXTBSY) or inspect another test's /proc udiskie.
static PROC_LOCK: Mutex<()> = Mutex::new(());

struct Sandbox {
    root: PathBuf,
    _lock: MutexGuard<'static, ()>,
}

impl Sandbox {
    fn new(tag: &str, with_udiskie: bool) -> Self {
        let _lock = PROC_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-test-default-udiskie-{tag}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join(".flea-test-sandbox"), "default udiskie test\n").unwrap();
        for dir in ["home", "config/hypr", "data/applications", "state"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(
            root.join("data/applications/com.thisisgm.flea.desktop"),
            "[Desktop Entry]\nName=Flea\nExec=flea %u\nMimeType=inode/directory;\n",
        )
        .unwrap();
        fs::write(
            root.join("config/hypr/bindings.lua"),
            "-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'folio' })\n",
        )
        .unwrap();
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
        if with_udiskie {
            script(&root, "udiskie", "exit 0\n");
        }
        Self { root, _lock }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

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
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("flea-test-default-udiskie-"))
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    flea::executable_file::write(&path, format!("#!/bin/sh\n{body}").as_bytes(), 0o700).unwrap();
}

fn ok(output: &Output) -> String {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn default_without_udiskie_claims_the_file_manager_and_leaves_udiskie_untouched() {
    let sandbox = Sandbox::new("claim-no-udiskie", true);
    let output = sandbox.run(&["--default", "--no-udiskie"]);
    let stdout = ok(&output);
    assert!(stdout.contains("inode/directory"), "{stdout}");
    assert!(
        stdout.contains("undo both with: flea --default off --no-udiskie"),
        "{stdout}"
    );
    assert!(!sandbox.path("config/udiskie").exists());
    let bindings = fs::read_to_string(sandbox.path("config/hypr/bindings.lua")).unwrap();
    assert!(bindings.contains("flea --gui"), "{bindings}");
}

#[test]
fn plain_default_still_claims_udiskie_and_plain_off_still_releases_it() {
    let sandbox = Sandbox::new("plain-roundtrip", true);
    let output = sandbox.run(&["--default"]);
    let stdout = ok(&output);
    assert!(
        stdout.contains("undo both with: flea --default off"),
        "{stdout}"
    );
    let config = sandbox.path("config/udiskie/config.yml");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        flea::udiskierule::rule_text()
    );

    let output = sandbox.run(&["--default", "off"]);
    ok(&output);
    assert!(!config.exists());
    assert!(!sandbox.path("config/udiskie").exists());
}

#[test]
fn default_off_without_udiskie_releases_the_file_manager_and_keeps_the_rule() {
    let sandbox = Sandbox::new("release-no-udiskie", true);
    ok(&sandbox.run(&["--default"]));
    let config = sandbox.path("config/udiskie/config.yml");
    let before = fs::read(&config).unwrap();

    let output = sandbox.run(&["--default", "off", "--no-udiskie"]);
    ok(&output);
    assert_eq!(fs::read(&config).unwrap(), before);
    let bindings = fs::read_to_string(sandbox.path("config/hypr/bindings.lua")).unwrap();
    assert!(!bindings.contains("flea --default: begin"), "{bindings}");
}

#[test]
fn udiskie_can_be_claimed_and_released_on_its_own() {
    let sandbox = Sandbox::new("udiskie-flag", true);
    let claim = ok(&sandbox.run(&["--udiskie"]));
    assert!(claim.starts_with("udiskie:"), "{claim}");
    let config = sandbox.path("config/udiskie/config.yml");
    assert_eq!(
        fs::read_to_string(&config).unwrap(),
        flea::udiskierule::rule_text()
    );

    let release = ok(&sandbox.run(&["--udiskie", "off"]));
    assert!(release.starts_with("udiskie:"), "{release}");
    assert!(!config.exists());
}

#[test]
fn udiskie_is_a_calm_skip_when_udiskie_is_not_installed() {
    let sandbox = Sandbox::new("udiskie-absent", false);
    let claim = ok(&sandbox.run(&["--udiskie"]));
    assert!(claim.contains("skipped, it is not installed"), "{claim}");
    assert!(!sandbox.path("config/udiskie").exists());

    let release = ok(&sandbox.run(&["--udiskie", "off"]));
    assert!(release.contains("nothing to undo"), "{release}");
    assert!(!sandbox.path("config/udiskie").exists());
}

#[test]
fn malformed_default_and_udiskie_flags_are_usage_errors() {
    let sandbox = Sandbox::new("usage", true);
    for (args, expected) in [
        (
            &["--default", "--no-udiskie", "off"][..],
            "--default takes nothing, off, or --no-udiskie",
        ),
        (
            &["--udiskie", "bogus"][..],
            "--udiskie takes nothing, or off",
        ),
    ] {
        let output = sandbox.run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(expected), "{args:?}: {stderr}");
    }
    assert!(!sandbox.path("config/udiskie").exists());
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

// A script's process carries the script's own name, so this stands in for a running udiskie of this sandbox alone.
fn running(sandbox: &Sandbox, args: &[&str]) -> RunningUdiskie {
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

// The restart itself has its own unit tests: it looks at every udiskie the user runs, and that list is the builder's.
#[test]
fn a_running_udiskie_is_skipped_on_another_config_and_handed_over_without_the_helper() {
    let sandbox = Sandbox::new("running", true);
    let config = sandbox.path("config/udiskie/config.yml");

    let custom = running(&sandbox, &["-c", "/elsewhere.yml"]);
    let output = sandbox.run(&["--udiskie"]);
    drop(custom);
    assert!(ok(&output).contains("skipped, it runs as"));
    assert!(!config.exists());

    let plain = running(&sandbox, &["--automount"]);
    let claim = sandbox.run(&["--udiskie"]);
    let release = sandbox.run(&["--udiskie", "off"]);
    drop(plain);
    let yourself = format!("{}udiskie --automount", flea::udiskierule::RESTART_YOURSELF);
    assert!(ok(&claim).contains(&yourself));
    assert!(ok(&release).contains(&yourself));
}

#[test]
fn a_failed_udiskie_step_exits_1_and_says_why() {
    let sandbox = Sandbox::new("failed", true);
    fs::create_dir_all(sandbox.path("config/udiskie/config.yml")).unwrap();
    let output = sandbox.run(&["--udiskie"]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.starts_with("flea: ") && stderr.contains("could not be read"),
        "{stderr}"
    );
}
