use super::*;
use flea::{protocol::RowFacts, ui_logic_file_search::Mode};

#[gpui::test]
fn goto_from_search_results_leaves_search(cx: &mut TestAppContext) {
    goto_from_results(cx, false);
}

#[gpui::test]
fn goto_from_a_tag_view_leaves_search(cx: &mut TestAppContext) {
    goto_from_results(cx, true);
}

fn goto_from_results(cx: &mut TestAppContext, tag: bool) {
    let root = scratch();
    let file = root.join("keys.toml");
    let target = root.to_str().unwrap();
    std::fs::write(&file, binding("ctrlshift", "Y", target)).unwrap();
    let (shell, mut cx, _requests) = mount(cx, file);
    if tag {
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.search_tag(0, "work", window, cx)
        });
    } else {
        press(&mut cx, "ctrl-f");
        cx.simulate_input("x");
        press(&mut cx, "ctrl-shift-y");
        assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/files"));
        shell.read_with(&cx, |shell, _| {
            assert!(shell.user_keys.goto.delivery.is_none())
        });
        press(&mut cx, "enter");
    }
    shell.read_with(&cx, |shell, _| {
        let search = &shell.panes[0].as_ref().unwrap().search.owner.session;
        assert_eq!(search.mode, Mode::Results);
        assert_eq!(search.query, if tag { "tag:work" } else { "x" });
    });

    press(&mut cx, "ctrl-shift-y");
    wait_for_goto(&shell, &mut cx);
    land(&shell, &mut cx, 0, target);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(!host.search.owner.active());
        assert!(!host.pane.state.search);
        assert_eq!(host.nav.history.paths(Stack::Back), ["/files"]);
    });
    cleanup(&root);
}

#[gpui::test]
fn reopening_a_search_cancels_a_pending_goto_even_without_a_new_query(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    press(&mut cx, "ctrl-f");
    cx.simulate_input("x");
    press(&mut cx, "enter");

    let release = suspend(&shell, &mut cx, Ok((0, 0)));
    let before = listing(&shell, &mut cx);
    press(&mut cx, "ctrl-f");
    shell.read_with(&cx, |shell, _| {
        assert!(shell.panes[0].as_ref().unwrap().search.owner.typing());
        assert!(shell.user_keys.goto.delivery.is_none());
    });
    press(&mut cx, "enter");
    release.send(()).unwrap();
    drain_worker(&shell, &mut cx);
    assert_eq!(listing(&shell, &mut cx), before);
    cleanup(&root);
}

#[gpui::test]
fn goto_stays_silent_across_dual_layout_and_focus_changes(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    shell.update_in(&mut cx, |shell, _, cx| {
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(Backend::test_channel().0);
        right.pane.use_executor(cx.background_executor().clone());
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
    });
    land(&shell, &mut cx, 1, "/right");

    for succeeds in [false, true] {
        let result = || {
            if succeeds {
                Ok((0, 0))
            } else {
                Err(io::ErrorKind::NotFound.into())
            }
        };
        for (view, side, next) in [
            (View::Columns, 0, Some(View::Dual)),
            (View::Dual, 0, Some(View::Columns)),
            (View::Dual, 1, Some(View::Columns)),
            (View::Dual, 0, None),
            (View::Dual, 1, None),
        ] {
            shell.update_in(&mut cx, |shell, window, cx| {
                shell.set_view(view, window, cx);
                assert_eq!(shell.view, view);
                shell.focus_pane(side, cx);
            });
            let before = listing(&shell, &mut cx);
            let release = suspend(&shell, &mut cx, result());
            shell.update_in(&mut cx, |shell, window, cx| {
                if let Some(next) = next {
                    shell.set_view(next, window, cx);
                    assert_eq!(shell.view, next);
                    assert!(shell.user_keys.goto.delivery.is_none());
                    shell.set_view(view, window, cx);
                } else {
                    shell.focus_pane(1 - side, cx);
                    assert_eq!(shell.focus_side, 1 - side);
                    assert!(shell.user_keys.goto.delivery.is_none());
                }
                shell.focus_pane(side, cx);
            });
            release.send(()).unwrap();
            drain_worker(&shell, &mut cx);
            assert_eq!(listing(&shell, &mut cx), before);
            assert_eq!(
                places(&shell, &mut cx),
                [Some("/files".into()), Some("/right".into())]
            );
            shell.update(&mut cx, |shell, cx| {
                shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
            });
        }
    }
    cleanup(&root);
}

#[gpui::test]
fn goto_stays_silent_when_quick_look_or_an_editor_opens(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _requests) = mount(cx, root.join("keys.toml"));
    shell.update_in(&mut cx, |shell, window, cx| {
        assert_eq!(
            shell.step(0, Step::Open("/preview".into()), window, cx),
            Ok(true)
        );
    });
    let file = RowFacts {
        name: "notes.txt".into(),
        icon: "text-plain".into(),
        source: Some("fixture".into()),
        ..RowFacts::default()
    };
    let rows = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.held.listing
    });
    crate::window::dispatch::test_shell::land(&shell, &mut cx, "/preview", vec![file], rows + 1);

    for chord in ["space", "f2", "ctrl-l"] {
        let is_open = |shell: &Shell, window: &Window, cx: &Context<Shell>| match chord {
            "space" => shell.quick_look_open(cx),
            "f2" => shell.rename.edit.is_some(),
            _ => shell.path_holds_keyboard(window, cx),
        };
        for closes_first in [false, true] {
            for result in [Ok((0, 0)), Err(io::ErrorKind::NotFound.into())] {
                let release = suspend(&shell, &mut cx, result);
                let before = listing(&shell, &mut cx);
                press(&mut cx, chord);
                shell.update_in(&mut cx, |shell, window, cx| {
                    assert!(is_open(shell, window, cx), "{chord}");
                    assert!(shell.user_keys.goto.delivery.is_none(), "{chord}");
                });
                if closes_first {
                    press(&mut cx, "escape");
                }
                release.send(()).unwrap();
                drain_worker(&shell, &mut cx);
                assert_eq!(listing(&shell, &mut cx), before);
                assert_eq!(places(&shell, &mut cx)[0].as_deref(), Some("/preview"));
                shell.update_in(&mut cx, |shell, window, cx| {
                    assert_eq!(is_open(shell, window, cx), !closes_first, "{chord}");
                    shell.status_messages(cx, |messages, _| assert!(messages.errors().is_empty()));
                });
                if !closes_first {
                    press(&mut cx, "escape");
                }
            }
        }
    }
    cleanup(&root);
}
