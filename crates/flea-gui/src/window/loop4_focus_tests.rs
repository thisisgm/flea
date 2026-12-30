use super::*;

#[gpui::test]
fn held_space_does_not_toggle_quick_look(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    let space = |held| press("space", Some(" "), None, Modifiers::none(), held);
    send(&shell, &mut cx, space(false));
    for _ in 0..3 {
        send(&shell, &mut cx, space(true));
        assert!(shell.read_with(&cx, |shell, cx| shell.quick_look_open(cx)));
    }
    send(
        &shell,
        &mut cx,
        press("up", None, None, Modifiers::none(), true),
    );
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor),
        1
    );
    send(&shell, &mut cx, space(false));
    send(&shell, &mut cx, space(true));
    assert!(!shell.read_with(&cx, |shell, cx| shell.quick_look_open(cx)));
}

#[gpui::test]
fn held_escape_after_composition_preserves_rename(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    cx.simulate_keystrokes("f2");
    shell.update(&mut cx, |shell, _| {
        let entry = &mut shell.rename.edit.as_mut().unwrap().entry;
        entry.select_all();
        entry.replace(None, "draft");
        entry.replace_and_mark(None, "a", None);
    });
    let escape = |held| press("escape", None, None, Modifiers::none(), held);
    for held in [false, true] {
        send(&shell, &mut cx, escape(held));
        let draft = shell.read_with(&cx, |shell, _| {
            shell
                .rename
                .edit
                .as_ref()
                .map(|edit| edit.entry.text.clone())
        });
        assert_eq!(draft.as_deref(), Some("draft"));
    }
    send(&shell, &mut cx, escape(false));
    assert!(shell.read_with(&cx, |shell, _| shell.rename.edit.is_none()));
}

#[gpui::test]
fn palette_search_erases_words_and_undoes(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    let query = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, cx| {
            shell
                .settings
                .sheet
                .as_ref()
                .unwrap()
                .read(cx)
                .sheet
                .query
                .clone()
        })
    };
    cx.simulate_keystrokes("ctrl-shift-p c o p y space p a t h ctrl-backspace");
    assert_eq!(query(&mut cx), "copy ");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(query(&mut cx), "copy path");
    cx.simulate_keystrokes("ctrl-shift-z");
    assert_eq!(query(&mut cx), "copy ");
}

#[gpui::test]
fn vim_redo_and_reload_are_bound_separately(cx: &mut TestAppContext) {
    let (shell, cx) = ready(cx, "vim");
    for (key, shift, expected) in [("z", true, "redo"), ("r", false, "reload")] {
        let control = Modifiers {
            control: true,
            shift,
            ..Modifiers::none()
        };
        let key = press(key, None, Some(key), control, false);
        let binding = shell.read_with(&cx, |shell, _| {
            shell.keyboard.lookup(
                "vim",
                flea::keys::Context::Listing,
                &key,
                Modifiers::none(),
                false,
            )
        });
        assert_eq!(binding, flea::keys::Match::Action(expected));
    }
}

#[gpui::test]
fn toolbar_focus_allows_window_shortcuts(cx: &mut TestAppContext) {
    for command in ["ctrl-shift-p", "?", "ctrl-,", "ctrl-l", "ctrl-r"] {
        let (shell, mut cx) = ready(cx, "default");
        cx.simulate_keystrokes("shift-tab");
        shell.update_in(&mut cx, |shell, window, cx| {
            assert_eq!(shell.focus_view(window, cx), "chrome");
        });
        cx.simulate_keystrokes(command);
        shell.update_in(&mut cx, |shell, window, cx| match command {
            "ctrl-shift-p" => assert!(shell
                .settings
                .sheet
                .as_ref()
                .unwrap()
                .read(cx)
                .sheet
                .is_palette()),
            "?" => assert!(shell.settings.sheet.is_some()),
            "ctrl-," => assert!(shell.settings.opened),
            "ctrl-l" => assert!(shell.path_holds_keyboard(window, cx)),
            "ctrl-r" => assert!(sent().iter().any(|line| line.contains(r#""c":"list""#))),
            _ => unreachable!(),
        });
    }
}

#[gpui::test]
fn typing_filter_and_jump_allow_palette_and_settings(cx: &mut TestAppContext) {
    for start in ["/ a", "; a"] {
        for command in ["ctrl-shift-p", "ctrl-,"] {
            let (shell, mut cx) = ready(cx, "default");
            cx.simulate_keystrokes(start);
            assert!(shell.read_with(&cx, |shell, _| shell.query_owns_pane_keys(0)));
            cx.simulate_keystrokes(command);
            shell.read_with(&cx, |shell, cx| {
                if command == "ctrl-shift-p" {
                    assert!(shell
                        .settings
                        .sheet
                        .as_ref()
                        .unwrap()
                        .read(cx)
                        .sheet
                        .is_palette());
                } else {
                    assert!(shell.settings.opened);
                }
            });
        }
    }
}

#[gpui::test]
fn held_preview_and_hidden_switches_keep_the_first_change(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data =
            flea::uistate::from_file(&flea::jsondoc::render(&shell.launch.settings.data));
    });
    let read = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.launch.settings.data.clone())
    };
    let flag = |data: &flea::jsondoc::Json, path: &[&str]| {
        flea::ui_logic_settings_pages::pages::is_true(data, path)
    };
    let alt = Modifiers {
        alt: true,
        ..Modifiers::none()
    };
    for (key, typed, modifiers, path) in [
        ("p", None, alt, &["preview", "list"] as &[&str]),
        (".", Some("."), Modifiers::none(), &["hidden"] as &[&str]),
    ] {
        let before = flag(&read(&mut cx), path);
        send(
            &shell,
            &mut cx,
            press(key, typed, Some(key), modifiers, false),
        );
        assert_ne!(flag(&read(&mut cx), path), before, "first press of {key}");
        send(
            &shell,
            &mut cx,
            press(key, typed, Some(key), modifiers, true),
        );
        assert_ne!(flag(&read(&mut cx), path), before, "held {key}");
        if key == "." {
            land(&shell, &mut cx, "/files", vec![row("notes.txt", false)], 2);
        }
        send(
            &shell,
            &mut cx,
            press(key, typed, Some(key), modifiers, false),
        );
        assert_eq!(flag(&read(&mut cx), path), before);
    }
}
