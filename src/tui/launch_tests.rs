use super::*;

// A helper that is not there is named in the sentence; any other spawn failure keeps its own cause.
#[test]
fn a_missing_helper_program_is_named_in_a_sentence() {
    let error = detached(Command::new("/nonexistent/flea-helper")).unwrap_err();
    assert_eq!(
        crate::error::io_message(&error),
        "Could not find the program /nonexistent/flea-helper"
    );
    let terminal = Command::new("xdg-terminal-exec");
    let named = missing(io::Error::from(io::ErrorKind::NotFound), &terminal);
    assert_eq!(
        crate::error::io_message(&named),
        "Could not find the program xdg-terminal-exec"
    );
    let denied = missing(io::Error::from(io::ErrorKind::PermissionDenied), &terminal);
    assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
}

use crate::backend::testdir::TestDir;
use crate::jsondoc::Json;
use crate::tui::{actions, input::Key, keymap::Map, wire};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, Instant};

fn wait_until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(Instant::now() < deadline, "terminal launch test timed out");
        thread::sleep(Duration::from_millis(1));
    }
}

impl Model {
    pub(in crate::tui) fn wait_for_terminal_workers(&mut self) {
        wait_until(|| {
            poll(self);
            (!self.terminal_launches.running()).then_some(())
        });
    }

    pub(in crate::tui) fn wait_for_terminal_launches(&mut self) {
        wait_until(|| {
            self.poll_launches();
            (!self.terminal_launches.running() && self.launches.is_empty()).then_some(())
        });
    }
}

const FIXTURE: &str = r#"#!/bin/sh
root=${FLEA_TEST_TERMINAL_ROOT:?}
[ -f "$root/.flea-test-sandbox" ] || exit 2
if [ "$1" = '--print-cmd=\0' ]; then
    printf '%s\n' "$$" > "$root/probe.pid"
    if [ "$FLEA_TEST_TERMINAL_MODE" = oversize ]; then
        printf 'ghostty\000%065537d' 0
        IFS= read -r reply < "$root/gate"
        exit 0
    fi
    IFS= read -r reply < "$root/gate"
    exit 1
fi
printf '%s\n' "$$" >> "$root/launch.pids"
printf '%s\0' "$@" > "$root/launch.args"
"#;

#[test]
fn both_terminal_keys_remain_responsive_during_gated_probes() {
    for action in ["openTerminal", "windowNew"] {
        for mode in ["gate", "timeout", "oversize"] {
            let fixture = TestDir::new("tui-terminal-probe");
            fixture.script("xdg-terminal-exec", FIXTURE);
            fixture.script("ghostty", "#!/bin/sh\nexit 44\n");
            assert!(Command::new("mkfifo")
                .arg(fixture.join("gate"))
                .status()
                .unwrap()
                .success());
            fixture.dir("folder with spaces");
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "tui::launch::tests::terminal_probe_child",
                    "--nocapture",
                ])
                .env(
                    "PATH",
                    std::env::join_paths([
                        fixture.path(),
                        Path::new("/usr/bin"),
                        Path::new("/bin"),
                    ])
                    .unwrap(),
                )
                .env("FLEA_TEST_TERMINAL_ROOT", fixture.path())
                .env("FLEA_TEST_TERMINAL_ACTION", action)
                .env("FLEA_TEST_TERMINAL_MODE", mode)
                .env(
                    "FLEA_TEST_PROBE_TIMEOUT_MS",
                    if mode == "oversize" { "5000" } else { "1000" },
                )
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{action} {mode}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            println!("{action} {mode}: one literal launch, probe and worker gone");
        }
    }
}

#[test]
fn terminal_probe_child() {
    let Some(root) = std::env::var_os("FLEA_TEST_TERMINAL_ROOT").map(std::path::PathBuf::from)
    else {
        return;
    };
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let mode = std::env::var("FLEA_TEST_TERMINAL_MODE").unwrap();
    let action = std::env::var("FLEA_TEST_TERMINAL_ACTION").unwrap();
    let mut gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("gate"))
        .unwrap();
    let folder = root.join("folder with spaces");
    let (mut wire, reader) = wire::echo_wire();
    let mut model = Model::new(folder.clone(), &Json::Null);
    // windowNew has no stock TUI chord. Give both actions a key through the same map and dispatcher.
    let map = Map::parse(&format!(
        "[[ctrl]]\nkey = \"T\"\naction = \"{action}\"\n[[text]]\nchar = \"?\"\naction = \"keymapSheet\""
    ));
    let started = Instant::now();
    actions::key(&mut model, &Key::character('T', "ctrl"), &map, &mut wire).unwrap();
    assert!(model.terminal_launches.running());
    let probe = wait_until(|| {
        fs::read_to_string(root.join("probe.pid"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
    });
    if mode == "gate" {
        actions::key(&mut model, &Key::character('?', ""), &map, &mut wire).unwrap();
        assert!(
            model.sheet,
            "second key was not handled while the FIFO was closed"
        );
        assert!(Path::new("/proc").join(probe.to_string()).exists());
        assert!(!root.join("launch.pids").exists());
        gate.write_all(b"go\n").unwrap();
    }
    model.wait_for_terminal_launches();
    if mode == "oversize" {
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "the cap must reject the probe before timeout"
        );
    }
    assert!(model.error.is_empty(), "{}", model.error);
    let launches = fs::read_to_string(root.join("launch.pids")).unwrap();
    let terminal = launches.trim().parse::<u32>().unwrap();
    assert_eq!(launches.lines().count(), 1);
    for pid in [probe, terminal] {
        assert!(
            !Path::new("/proc").join(pid.to_string()).exists(),
            "child {pid} was not reaped"
        );
    }
    assert!(fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|task| fs::read_to_string(task.unwrap().path().join("comm")).ok())
        .all(|name| name.trim() != "flea-terminal"));
    let mut expected = b"--dir=".to_vec();
    expected.extend_from_slice(folder.as_os_str().as_bytes());
    expected.push(0);
    if action == "windowNew" {
        expected.extend_from_slice(b"--\0");
        expected.extend_from_slice(std::env::current_exe().unwrap().as_os_str().as_bytes());
        expected.extend_from_slice(b"\0--tui\0");
        expected.extend_from_slice(folder.as_os_str().as_bytes());
        expected.push(0);
    }
    assert_eq!(fs::read(root.join("launch.args")).unwrap(), expected);
    wire::finish(wire, reader);
}

#[test]
fn a_full_terminal_queue_reports_the_cap() {
    let mut model = Model::new(Path::new("/nonexistent").to_owned(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();
    for _ in 0..MAX_PENDING_TERMINALS {
        terminal(&mut model, false).unwrap();
    }
    let error = terminal(&mut model, false).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    model.fail_io(&error);
    assert_eq!(
        model.error,
        "Still opening the last terminal; try again in a moment."
    );
    assert_eq!(model.terminal_launches.0.len(), MAX_PENDING_TERMINALS);
}

#[test]
fn a_panicked_launch_worker_is_named_in_the_footer() {
    let mut model = Model::new(Path::new("/nonexistent").to_owned(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();
    let label = "keys.action.openTerminal";
    model
        .terminal_launches
        .0
        .push((label, thread::spawn(|| panic!("fixture"))));
    model.wait_for_terminal_workers();
    assert_eq!(
        model.error,
        format!(
            "{} could not finish (the launch worker panicked)",
            model.i18n.tr(label)
        )
    );
}
