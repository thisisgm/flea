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
            (!self.pending_launches.running()).then_some(())
        });
    }

    pub(in crate::tui) fn wait_for_terminal_launches(&mut self) {
        wait_until(|| {
            self.poll_launches();
            (!self.pending_launches.running() && self.launches.is_empty()).then_some(())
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
    actions::key(&mut model, &Key::character('T', "ctrl"), &map, &mut wire).unwrap();
    assert!(model.pending_launches.running());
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
    // Oversize cap error kind (InvalidData vs TimedOut) is proven in terminal_launch_probe_tests.
    model.wait_for_terminal_launches();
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
    // Linux pthread_join returns on CLONE_CHILD_CLEARTID before release_task unlinks /proc/self/task/<tid>.
    wait_until(|| {
        fs::read_dir("/proc/self/task")
            .unwrap()
            .filter_map(|task| fs::read_to_string(task.unwrap().path().join("comm")).ok())
            .all(|name| name.trim() != "flea-launch")
            .then_some(())
    });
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
    for _ in 0..MAX_PENDING_LAUNCHES {
        terminal(&mut model, false).unwrap();
    }
    let error = terminal(&mut model, false).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    model.fail_io(&error);
    assert_eq!(
        model.error,
        "Still opening the last terminal; try again in a moment."
    );
    assert_eq!(model.pending_launches.0.len(), MAX_PENDING_LAUNCHES);
}

#[test]
fn a_panicked_launch_worker_is_named_in_the_footer() {
    let mut model = Model::new(Path::new("/nonexistent").to_owned(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();
    let label = "keys.action.openTerminal";
    model
        .pending_launches
        .0
        .push(LaunchJob {
            label,
            on_quit: OnQuit::Join,
            worker: thread::spawn(|| panic!("fixture")),
        });
    model.wait_for_terminal_workers();
    assert_eq!(
        model.error,
        format!(
            "{} could not finish (the launch worker panicked)",
            model.i18n.tr(label)
        )
    );
}

#[test]
fn agent_and_file_open_keep_input_responsive_during_scope_probes() {
    use crate::open::scope_tests::{assert_scope_child, scope_child, scope_fixture};

    for route in ["openAgent", "open", "menu"] {
        let Some(fixture) = scope_fixture() else { return };
        fixture.dir("folder with spaces");
        fixture.file("folder with spaces/notes.txt", "plain text");
        fixture.script(
            "systemd-run",
            r#"#!/bin/sh
while [ "$1" != -- ]; do
    [ "$#" -gt 0 ] || exit 2
    shift
done
shift
printf 'scoped\n' > "$FLEA_TEST_SCOPE_ROOT/scope"
exec "$@"
"#,
        );
        let recorder = r#"#!/bin/sh
printf '%s\n' "$$" "$PWD" "$@" > "$FLEA_TEST_SCOPE_ROOT/launch"
exit "${FLEA_TEST_SCOPE_EXIT:?}"
"#;
        fixture.script("omarchy", recorder);
        fixture.script("gio", recorder);
        let output = scope_child(&fixture, "tui::launch::tests::scope_probe_child")
            .env("FLEA_TEST_SCOPE_ROUTE", route)
            .env("FLEA_TEST_SCOPE_EXIT", if route == "open" { "0" } else { "37" })
            .output()
            .unwrap();
        assert_scope_child(output);
    }
}

#[test]
fn scope_probe_child() {
    use crate::open::scope_tests::{read_auth, scope_root};
    use crate::tui::model::Row;
    use std::os::unix::net::UnixListener;

    let Some(root) = scope_root() else { return };
    let route = std::env::var("FLEA_TEST_SCOPE_ROUTE").unwrap();
    let folder = root.join("folder with spaces");
    let target = folder.join("notes.txt");
    let manager = UnixListener::bind(root.join("systemd/private")).unwrap();
    let (mut wire, reader) = wire::echo_wire();
    let mut model = Model::new(folder.clone(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();
    let map = Map::parse(&format!(
        "[[ctrl]]\nkey = \"T\"\naction = \"{route}\"\n[[text]]\nchar = \"?\"\naction = \"keymapSheet\""
    ));
    if route == "menu" {
        model.menu_action = "open".into();
        model.menu_path = target.clone();
        let reply = format!(
            r#"{{"t":"menuaction","op":"validate","action":"open","id":0,"ok":true,"paths":["{}"]}}"#,
            crate::json::escape(target.to_str().unwrap())
        );
        model.receive(crate::jsondoc::parse(&reply).unwrap(), &mut wire).unwrap();
    } else {
        let row = crate::jsondoc::parse(r#"{"n":"notes.txt"}"#).unwrap();
        model.rows.insert(0, Row::parse(&row, &[]));
        actions::key(&mut model, &Key::character('T', "ctrl"), &map, &mut wire).unwrap();
    }
    assert!(model.pending_launches.running());
    let (mut stream, _) = manager.accept().unwrap();
    let auth = read_auth(&stream);
    assert!(auth.starts_with(b"\0AUTH EXTERNAL ") && auth.ends_with(b"\r\n"));
    actions::key(&mut model, &Key::character('?', ""), &map, &mut wire).unwrap();
    assert!(model.sheet, "{route}: second key must dispatch before OK");
    assert!(!root.join("launch").exists(), "{route}: still awaiting OK");
    if route == "open" { model.fail("Previous operation failed".into()); }
    stream.write_all(b"OK 0123456789abcdef\r\n").unwrap();
    model.wait_for_terminal_launches();
    assert!(root.join("scope").is_file(), "{route}: scope probe timed out");
    let launch = fs::read_to_string(root.join("launch")).unwrap();
    let lines: Vec<_> = launch.lines().collect();
    assert!(!Path::new("/proc").join(lines[0]).exists(), "{route}: unreaped child");
    match route.as_str() {
        "openAgent" => {
            assert_eq!(&lines[1..], [folder.to_str().unwrap(), "agent", "--pick"]);
            assert!(model.error.contains("exit status: 37"), "{}", model.error);
        }
        "open" | "menu" => {
            assert_eq!(&lines[2..], ["open", target.to_str().unwrap()]);
            if route == "open" {
                assert!(model.error.is_empty(), "{}", model.error);
            } else {
                assert_eq!(model.error, "No application on this system opened that file.");
            }
        }
        _ => unreachable!(),
    }
    wire::finish(wire, reader);
}

#[test]
fn quit_returns_while_gio_is_blocked() {
    use crate::open::scope_tests::{assert_scope_child, scope_child};

    let fixture = TestDir::new("tui-quit-open");
    fixture.file("notes.txt", "plain text");
    assert!(Command::new("mkfifo")
        .arg(fixture.join("gate"))
        .status()
        .unwrap()
        .success());
    fixture.script(
        "gio",
        r#"#!/bin/bash
root=${FLEA_TEST_SCOPE_ROOT:?}
exec 3<>"$root/gate"
printf '%s\n' "$$" > "$root/gio.pid"
if IFS= read -r -t 5 reply <&3; then
    printf 'released\n' > "$root/gio.done"
fi
"#,
    );
    let output = scope_child(&fixture, "tui::launch::tests::quit_while_opening_child")
        .env("FLEA_NO_SYSTEMD_SCOPE", "1")
        .output()
        .unwrap();
    assert_scope_child(output);
}

#[test]
fn quit_while_opening_child() {
    use crate::open::scope_tests::scope_root;
    use crate::tui::model::Row;

    let Some(root) = scope_root() else { return };
    let mut gate = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join("gate"))
        .unwrap();
    let (mut wire, reader) = wire::echo_wire();
    let mut model = Model::new(root.clone(), &Json::Null);
    let row = crate::jsondoc::parse(r#"{"n":"notes.txt"}"#).unwrap();
    model.rows.insert(0, Row::parse(&row, &[]));
    let map = Map::parse(
        "[[ctrl]]\nkey = \"T\"\naction = \"open\"\n[[text]]\nchar = \"q\"\naction = \"quit\"",
    );
    actions::key(&mut model, &Key::character('T', "ctrl"), &map, &mut wire).unwrap();
    let pid = wait_until(|| {
        fs::read_to_string(root.join("gio.pid"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
    });
    let process = Path::new("/proc").join(pid.to_string());

    actions::key(&mut model, &Key::character('q', ""), &map, &mut wire).unwrap();
    assert!(model.quit);
    let started = Instant::now();
    drop(model);
    let elapsed = started.elapsed();

    gate.write_all(b"go\n").unwrap();
    wait_until(|| (!process.exists()).then_some(()));
    wire::finish(wire, reader);
    assert!(elapsed < Duration::from_secs(1), "quit waited for gio: {elapsed:?}");
    assert!(root.join("gio.done").is_file(), "gio exited before release");
}

#[path = "launch_print_tests.rs"]
mod printer;
