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
) -> (Entity<Shell>, &mut VisualTestContext, impl Sized + use<>) {
    let (backend, requests) = Backend::test_channel();
    let (shell, cx) = mount_with_backend(cx, file, backend, Shell::follow_user_keys);
    (shell, cx, requests)
}

fn places(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [Option<String>; 2] {
    shell.update(cx, |shell, _| {
        std::array::from_fn(|i| shell.panes[i].as_ref().map(|host| host.pane.place().into()))
    })
}

fn land(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    shell.update_in(cx, |shell, window, cx| {
        let listing = shell.panes[side].as_ref().unwrap().pane.held.listing + 1;
        for reply in [
            Reply::Listed {
                path: path.into(),
                total: 0,
            },
            Reply::Rows {
                start: 0,
                rows: vec![],
                listing,
            },
        ] {
            shell.receive(side, Event::Reply(reply), window, cx);
        }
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
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (left, _left_requests) = Backend::test_channel();
    let (backend, _right_requests) = Backend::test_channel();
    let (shell, cx) = mount_with_backend(cx, file, left, |shell, window, cx| {
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(backend);
        right.pane.use_executor(cx.background_executor().clone());
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
        shell.view = View::Dual;
        shell.focus_pane(1, cx);
        shell.follow_user_keys(window, cx);
    });
    press(cx, "ctrl-shift-y");
    assert_eq!(
        places(&shell, cx),
        [Some("/files".into()), Some(target.into())]
    );
    land(&shell, cx, 1, target);
    press(cx, "ctrl-shift-y");
    shell.update(cx, |shell, _| {
        let right = shell.panes[1].as_ref().unwrap();
        assert!(!right.pane.busy());
        assert_eq!(right.nav.history.paths(Stack::Back), ["/right"]);
        assert_eq!(right.nav.counters.lists, 1);
    });
    press(cx, "shift-h");
    land(&shell, cx, 1, "/right");
    assert_eq!(
        places(&shell, cx),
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
    let (shell, cx, _requests) = mount(cx, file);
    press(cx, "ctrl-l");
    press(cx, "ctrl-shift-y");
    assert_eq!(places(&shell, cx)[0].as_deref(), Some("/files"));
    press(cx, "escape");

    let home = PathBuf::from(std::env::var_os("HOME").expect("test HOME"));
    let path = bytename::path_text(&home);
    press(cx, "ctrl-shift-y");
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(path.as_ref()));
    land(&shell, cx, 0, &path);
    press(cx, "ctrl-shift-u");
    assert_eq!(
        places(&shell, cx)[0].as_deref(),
        Some(format!("{path}/..").as_str())
    );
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
    let (shell, cx, _requests) = mount(cx, file.clone());
    for (chord, path, detail) in [
        ("ctrl-shift-y", &missing, "item not found"),
        ("ctrl-shift-u", &file, "not a folder"),
        ("ctrl-shift-i", &denied, "permission denied"),
    ] {
        if path == &denied && check_directory(path).is_ok() {
            continue;
        }
        press(cx, chord);
        assert_eq!(places(&shell, cx)[0].as_deref(), Some("/files"));
        shell.update(cx, |shell, cx| {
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
    let (shell, cx, _requests) = mount(cx, file.clone());
    press(cx, ",");
    shell.update(cx, |shell, cx| {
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
    let (shell, cx, _requests) = mount(cx, file.clone());
    shell.update(cx, |shell, _| {
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[Verdict::Taken("copy")]
        );
    });
    press(cx, "ctrl-c");
    assert_eq!(places(&shell, cx)[0].as_deref(), Some("/files"));
    let second = binding("ctrl", "C", "/no-such-folder");
    let replaces = "replaces = \"copy\"\n";
    std::fs::write(&file, entry + replaces + &second + replaces).unwrap();
    await_keys(|| {
        cx.run_until_parked();
        shell.update(cx, |shell, _| {
            shell.user_keys.facts.current_verdicts("default")
                == Some(&[Verdict::Replaces("copy"), Verdict::Repeated])
        })
    });
    press(cx, "ctrl-c");
    assert_eq!(places(&shell, cx)[0].as_deref(), Some(target));
    cleanup(&root);
}

#[gpui::test]
fn goto_discards_a_check_after_navigation_or_a_newer_shortcut(cx: &mut TestAppContext) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, cx, _requests) = mount(cx, file);
    for key in [false, true] {
        let (release, wait) = async_channel::bounded::<()>(1);
        shell.update_in(cx, |shell, window, cx| {
            shell.check_user_goto(
                "/stale".into(),
                |path, worker| {
                    worker.spawn(async move {
                        let _ = wait.recv().await;
                        Ok(path)
                    })
                },
                window,
                cx,
            );
        });
        cx.run_until_parked();
        if key {
            press(cx, "ctrl-shift-y");
        } else {
            shell.update_in(cx, |shell, window, cx| {
                assert_eq!(
                    shell.step(0, Step::Open("/newer".into()), window, cx),
                    Ok(true)
                );
            });
        }
        let _ = release.try_send(());
        cx.run_until_parked();
        assert_eq!(
            places(&shell, cx)[0].as_deref(),
            Some(if key { target } else { "/newer" })
        );
    }
    cleanup(&root);
}
