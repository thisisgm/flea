use super::*;
use crate::{
    backend::{Backend, Event},
    navigation::history::Stack,
    window::{
        pane::PaneHost,
        user_keys_tests::{await_keys, cleanup, mount_with_backend, scratch},
    },
};
use flea::{keys::user::Verdict, protocol::Reply, ui_logic_settings_pages::pages::USER_KEYS};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn binding(table: &str, key: &str, path: &str) -> String {
    format!("[[{table}]]\nkey = \"{key}\"\naction = \"goto\"\npath = \"{path}\"\n")
}

fn press(cx: &mut VisualTestContext, chord: &str) {
    cx.simulate_keystrokes(chord);
    cx.run_until_parked();
}

fn mount(
    cx: &mut TestAppContext,
    file: PathBuf,
) -> (Entity<Shell>, VisualTestContext, impl Sized + use<>) {
    let (backend, requests) = Backend::test_channel();
    let (shell, cx) = mount_with_backend(cx, file, backend, Shell::follow_user_keys);
    (shell, cx, requests)
}

fn wait_for_goto(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| shell.user_keys.goto.delivery.is_none())
    });
}

fn places(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [Option<String>; 2] {
    shell.update(cx, |shell, _| {
        std::array::from_fn(|i| shell.panes[i].as_ref().map(|host| host.pane.place().into()))
    })
}

fn land(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    land_listing(shell, cx, side, path, "");
}

fn land_with_identity(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    path: &str,
    (dev, ino): Identity,
) {
    land_listing(
        shell,
        cx,
        0,
        path,
        &format!(r#","folderDev":{dev},"folderIno":{ino}"#),
    );
}

fn land_listing(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
    path: &str,
    facts: &str,
) {
    shell.update_in(cx, |shell, window, cx| {
        let pane = &shell.panes[side].as_ref().unwrap().pane;
        let listing = pane.held.listing + 1;
        let request = pane.test_request();
        let request = request.map_or_else(String::new, |n| format!(r#","pickerGen":{n}"#));
        let header = format!(
            r#"{{"t":"listed","path":"{}","n":0{facts}{request}}}"#,
            flea::json::escape(path)
        );
        shell.receive(side, Backend::test_wire_line(&header), window, cx);
        let rows = Reply::Rows {
            start: 0,
            rows: vec![],
            listing,
        };
        let event = Event::test_answer(rows, &shell.panes[side].as_ref().unwrap().pane);
        shell.receive(side, event, window, cx);
    });
    cx.run_until_parked();
    shell.update(cx, |shell, _| {
        assert_eq!(shell.panes[side].as_ref().unwrap().pane.path(), path);
    });
}

#[gpui::test]
fn goto_moves_only_the_focused_pane_and_back_returns_without_duplicate_history(
    cx: &mut TestAppContext,
) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    let unnormalized = format!("{target}//missing/../");
    std::fs::write(&file, binding("ctrlshift", "Y", &unnormalized)).unwrap();
    let (left, _left_requests) = Backend::test_channel();
    let (backend, _right_requests) = Backend::test_channel();
    let (shell, mut cx) = mount_with_backend(cx, file, left, |shell, window, cx| {
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(backend);
        right.pane.use_executor(cx.background_executor().clone());
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
        shell.view = View::Dual;
        shell.focus_pane(1, cx);
        shell.follow_user_keys(window, cx);
    });
    press(&mut cx, "ctrl-shift-y");
    wait_for_goto(&shell, &mut cx);
    assert_eq!(
        places(&shell, &mut cx),
        [Some("/files".into()), Some(target.into())]
    );
    land(&shell, &mut cx, 1, target);
    press(&mut cx, "ctrl-shift-y");
    wait_for_goto(&shell, &mut cx);
    shell.update(&mut cx, |shell, _| {
        let right = shell.panes[1].as_ref().unwrap();
        assert!(!right.pane.busy());
        assert_eq!(right.nav.history.paths(Stack::Back), ["/right"]);
        assert_eq!(right.nav.counters.lists, 1);
    });
    press(&mut cx, "shift-h");
    land(&shell, &mut cx, 1, "/right");
    assert_eq!(
        places(&shell, &mut cx),
        [Some("/files".into()), Some("/right".into())]
    );
    cleanup(&root);
}

#[gpui::test]
fn goto_expands_home_and_keeps_shortcuts_out_of_the_path_bar(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    std::fs::write(
        &file,
        binding("ctrlshift", "Y", "~") + &binding("ctrlshift", "U", "~/.."),
    )
    .unwrap();
    let (shell, mut cx, _requests) = mount(cx, file);
    press(&mut cx, "ctrl-l");
    press(&mut cx, "ctrl-shift-y");
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/files"));
    press(&mut cx, "escape");

    let home = std::env::var_os("HOME").expect("test HOME");
    let home = expand("~", Some(&home)).unwrap();
    let path = bytename::path_text(&home);
    press(&mut cx, "ctrl-shift-y");
    wait_for_goto(&shell, &mut cx);
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(path.as_ref()));
    land(&shell, &mut cx, 0, &path);
    press(&mut cx, "ctrl-shift-u");
    wait_for_goto(&shell, &mut cx);
    let parent = bytename::path_text(home.parent().unwrap_or(&home));
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(parent.as_ref()));
    cleanup(&root);
}

#[test]
fn goto_home_requires_an_absolute_home_and_keeps_shell_variables_literal() {
    assert_eq!(expand("~", None), None);
    assert_eq!(expand("~/dir", Some(OsStr::new("relative"))), None);
    assert_eq!(expand("/$HOME", None), Some(PathBuf::from("/$HOME")));
    assert_eq!(
        expand("~//$DIR", Some(OsStr::new("/home/test"))),
        Some(PathBuf::from("/home/test/$DIR"))
    );
}

#[gpui::test]
fn goto_reports_missing_files_and_unreadable_directories_without_changing_panes(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch();
    let file = root.join("keys.toml");
    let missing = root.join("missing");
    let denied = root.join("locked");
    std::fs::create_dir(&denied).unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
    std::fs::write(
        &file,
        binding("ctrlshift", "Y", missing.to_str().unwrap())
            + &binding("ctrlshift", "U", file.to_str().unwrap())
            + &binding("ctrlshift", "I", denied.to_str().unwrap()),
    )
    .unwrap();
    let (shell, mut cx, _requests) = mount(cx, file.clone());
    for (chord, path, detail) in [
        ("ctrl-shift-y", &missing, "item not found"),
        ("ctrl-shift-u", &file, "not a folder"),
        ("ctrl-shift-i", &denied, "permission denied"),
    ] {
        if path == &denied && check_destination(path).is_ok() {
            continue;
        }
        press(&mut cx, chord);
        wait_for_goto(&shell, &mut cx);
        assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/files"));
        shell.update(&mut cx, |shell, cx| {
            shell.status_messages(cx, |messages, _| {
                let error = &messages.errors().last().expect("status error").text;
                assert!(
                    error.contains(path.to_str().unwrap()) && error.contains(detail),
                    "{error}"
                );
                assert!(messages.shown().is_error);
            });
            assert!(shell.panes[0]
                .as_ref()
                .unwrap()
                .nav
                .history
                .paths(Stack::Back)
                .is_empty());
        });
    }
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o700)).unwrap();
    cleanup(&root);
}

#[gpui::test]
fn goto_settings_shows_the_configured_path_and_refuses_bad_rows(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let mut text = binding("ctrlshift", "Y", "~/Still Missing");
    let mut errors = Vec::new();
    for (action, field, detail) in [
        ("goto", "", "goto requires a nonempty path"),
        ("goto", "path = \"\"\n", "goto requires a nonempty path"),
        (
            "goto",
            "path = \"relative\"\n",
            "goto path must be absolute",
        ),
        ("goto", "path = \"~other\"\n", "goto path must be absolute"),
        (
            "goto",
            "path = \"smb://host/share\"\n",
            "goto path must be absolute",
        ),
        (
            "goto",
            "path = \"/fold\\ter\"\n",
            "without control characters",
        ),
        (
            "copy",
            "path = \"/folder\"\n",
            "path is only allowed for goto",
        ),
    ] {
        errors.push((text.lines().count() + 1, detail));
        text.push_str(&format!(
            "[[ctrlshift]]\nkey = \"U\"\naction = \"{action}\"\n{field}"
        ));
    }
    std::fs::write(&file, text).unwrap();
    let (shell, mut cx, _requests) = mount(cx, file.clone());
    press(&mut cx, ",");
    shell.update(&mut cx, |shell, cx| {
        assert_eq!(shell.user_keys.facts.keys.bindings.len(), 1);
        assert_eq!(shell.user_keys.said.len(), errors.len());
        for (stderr, (line, detail)) in shell.user_keys.said.iter().zip(&errors) {
            assert!(
                stderr.starts_with(&format!("flea: {}:{line}: ", file.display()))
                    && stderr.contains(detail),
                "{stderr}"
            );
        }
        shell
            .settings
            .panel
            .as_ref()
            .unwrap()
            .update(cx, |view, _| {
                view.panel.show_section("keys");
                let rows = &view.panel.rows;
                let row = rows.iter().find(|row| row.id == USER_KEYS).unwrap();
                assert_eq!(
                    row.items[0].label.resolve(&view.panel.catalog),
                    "Go to ~/Still Missing"
                );
                for (line, _) in &errors {
                    assert!(rows.iter().any(|row| row.label.resolve(&view.panel.catalog)
                        == format!("Line {line} of keys.toml is not a binding.")));
                }
            });
    });
    cleanup(&root);
}

#[gpui::test]
fn goto_reloads_and_the_first_replacement_wins(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    let entry = binding("ctrl", "C", target);
    std::fs::write(&file, &entry).unwrap();
    let (shell, mut cx, _requests) = mount(cx, file.clone());
    shell.update(&mut cx, |shell, _| {
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[Verdict::Taken("copy")]
        );
    });
    press(&mut cx, "ctrl-c");
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/files"));
    let second = binding("ctrl", "C", "/no-such-folder");
    let replaces = "replaces = \"copy\"\n";
    std::fs::write(&file, entry + replaces + &second + replaces).unwrap();
    await_keys(|| {
        cx.run_until_parked();
        shell.update(&mut cx, |shell, _| {
            shell.user_keys.facts.current_verdicts("default")
                == Some(&[Verdict::Replaces("copy"), Verdict::Repeated])
        })
    });
    press(&mut cx, "ctrl-c");
    wait_for_goto(&shell, &mut cx);
    assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(target));
    cleanup(&root);
}

#[path = "user_key_goto_race_tests.rs"]
mod races;

#[gpui::test]
fn user_keys_goto_ctrl_shift_d_opens_downloads(cx: &mut TestAppContext) {
    const FIXTURE: &str = "FLEA_TEST_GOTO_DOWNLOADS";
    if let Some(root) = std::env::var_os(FIXTURE) {
        let root = PathBuf::from(root);
        let file = root.join("keys.toml");
        std::fs::write(&file, binding("ctrlshift", "D", "~/Downloads")).unwrap();
        let (shell, mut cx, _requests) = mount(cx, file);
        press(&mut cx, "ctrl-shift-d");
        wait_for_goto(&shell, &mut cx);
        let downloads = root.join("Downloads");
        let path = bytename::path_text(&downloads);
        assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some(path.as_ref()));
        land(&shell, &mut cx, 0, &path);
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        return;
    }

    let root = scratch();
    std::fs::create_dir(root.join("Downloads")).unwrap();
    let thread = std::thread::current();
    let test = thread.name().unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(FIXTURE, &root)
        .env("HOME", &root)
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .output()
        .unwrap();
    cleanup(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{stdout}\n{stderr}"
    );
}
