use super::*;

fn refreshed_pair(
    cx: &mut TestAppContext,
    preset: &str,
    key: &str,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = ready(cx, preset);
    shell.update(&mut cx, |shell, _| {
        let clock = &mut shell.panes[0].as_mut().unwrap().pane.clock;
        clock.use_manual();
        clock.advance_manual(std::time::Duration::from_millis(100));
    });
    cx.simulate_keystrokes(key);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.transfer_refresh(0, window, cx)
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![row("beta", true), row("notes.txt", false)],
        2,
    );
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor),
        1
    );
    let _ = sent();
    cx.simulate_keystrokes(key);
    (shell, cx)
}

#[gpui::test]
fn loop4_refresh_trash_confirmation_follows_the_same_file_to_its_new_row(cx: &mut TestAppContext) {
    let _ = refreshed_pair(cx, "default", "d");
    assert!(sent().iter().any(|line| line.contains(r#""c":"trash""#)));
}

#[gpui::test]
fn loop4_r2_dd_does_not_fall_back_from_vanished_marks_to_unmarked_cursor(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        let clock = &mut host.pane.clock;
        clock.use_manual();
        clock.advance_manual(std::time::Duration::from_millis(100));
        // Mark alpha (0) and beta (1), keeping cursor on unmarked notes.txt (2).
        *host.selected = vec![0, 1];
        host.input.selection.sync(&host.selected);
    });
    cx.simulate_keystrokes("d");
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.transfer_refresh(0, window, cx)
    });
    land(&shell, &mut cx, "/files", vec![row("notes.txt", false)], 2);
    let locate_id = shell.read_with(&cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .nav
            .anchor
            .as_ref()
            .and_then(|anchor| anchor.locate)
    });
    if let Some(id) = locate_id {
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.receive(
                    0,
                    crate::backend::Event::Located(crate::backend::Located {
                        directory: "/files".into(),
                        path: String::new(),
                        index: -1,
                        id: Some(id),
                        transfer: 0,
                        ok: true,
                        matches: Vec::new(),
                    }),
                    window,
                    cx,
                );
            });
        });
        cx.run_until_parked_with_frame();
    }
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.selected.is_empty());
        assert_eq!(host.pane.cursor, 0);
    });
    let _ = sent();
    cx.simulate_keystrokes("d");
    assert!(
        sent().iter().all(|line| !line.contains(r#""c":"trash""#)),
        "dd must not fall back to unmarked notes.txt after marked files vanish"
    );
}

#[gpui::test]
fn loop4_r2_dd_does_not_carry_across_missing_source_or_kind_change(cx: &mut TestAppContext) {
    for (before, after) in [
        (
            flea::protocol::RowFacts {
                name: "notes.txt".into(),
                dir: false,
                source: None,
                ..Default::default()
            },
            flea::protocol::RowFacts {
                name: "notes.txt".into(),
                dir: true,
                source: Some("1:99:16384".into()),
                ..Default::default()
            },
        ),
        (
            row("notes.txt", false),
            flea::protocol::RowFacts {
                name: "notes.txt".into(),
                dir: false,
                source: None,
                ..Default::default()
            },
        ),
    ] {
        let (shell, mut cx) = open_root(cx, "default");
        land(&shell, &mut cx, "/files", vec![before], 1);
        shell.update(&mut cx, |shell, _| {
            let clock = &mut shell.panes[0].as_mut().unwrap().pane.clock;
            clock.use_manual();
            clock.advance_manual(std::time::Duration::from_millis(100));
        });
        let _ = sent();
        cx.simulate_keystrokes("d");
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.transfer_refresh(0, window, cx)
        });
        land(&shell, &mut cx, "/files", vec![after], 2);
        let _ = sent();
        cx.simulate_keystrokes("d");
        assert!(
            sent().iter().all(|line| !line.contains(r#""c":"trash""#)),
            "dd must not carry across missing source or replaced entry kind"
        );
    }
}

#[gpui::test]
fn loop4_refresh_vim_pair_follows_the_same_file_to_its_new_row(cx: &mut TestAppContext) {
    let (shell, cx) = refreshed_pair(cx, "vim", "g");
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor),
        0
    );
}

#[gpui::test]
fn loop4_refresh_pair_does_not_follow_a_different_file_or_folder(cx: &mut TestAppContext) {
    for folder in ["/files", "/other"] {
        let (shell, mut cx) = ready(cx, "default");
        cx.simulate_keystrokes("d");
        shell.update_in(&mut cx, |shell, window, cx| {
            if folder == "/files" {
                shell.transfer_refresh(0, window, cx);
            } else {
                let _ = shell.step(
                    0,
                    crate::window::navigate::Step::Open(folder.into()),
                    window,
                    cx,
                );
            }
        });
        let file = if folder == "/files" {
            "other.txt"
        } else {
            "notes.txt"
        };
        land(&shell, &mut cx, folder, vec![row(file, false)], 2);
        let _ = sent();
        cx.simulate_keystrokes("d");
        assert!(sent().iter().all(|line| !line.contains(r#""c":"trash""#)));
    }
}

#[gpui::test]
fn loop4_refresh_jump_keeps_typing_across_sheets(cx: &mut TestAppContext) {
    for palette in [true, false] {
        let (shell, mut cx) = ready(cx, "default");
        cx.simulate_keystrokes("; r e");
        if palette {
            cx.simulate_keystrokes("ctrl-shift-p");
        } else {
            shell.update_in(&mut cx, |shell, window, cx| shell.open_sheet(window, cx));
            cx.run_until_parked_with_frame();
        }
        assert!(shell.read_with(&cx, |shell, _| shell.settings.sheet.is_some()));
        cx.simulate_keystrokes("escape p");
        shell.update_in(&mut cx, |shell, window, _| {
            assert!(shell.settings.sheet.is_none());
            assert!(shell.focus.is_focused(window));
            let jump = &shell.panes[0].as_ref().unwrap().jump.owner;
            assert!(jump.typing());
            assert_eq!(jump.query(), "rep");
        });
    }
}

#[gpui::test]
fn loop4_refresh_find_keeps_typing_across_the_palette(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    cx.simulate_keystrokes("ctrl-f n e e d l e ctrl-shift-p");
    assert!(shell.read_with(&cx, |shell, _| shell.settings.sheet.is_some()));
    cx.simulate_keystrokes("escape s");
    shell.update_in(&mut cx, |shell, window, _| {
        assert!(shell.settings.sheet.is_none());
        assert!(shell.focus.is_focused(window));
        let search = &shell.panes[0].as_ref().unwrap().search.owner;
        assert!(search.typing());
        assert_eq!(search.entry.borrow().text, "needles");
    });
}

fn focus_chrome_or_rail(shell: &Entity<Shell>, cx: &mut VisualTestContext, rail: bool) {
    if rail {
        shell.update_in(cx, |shell, window, cx| {
            window.focus(&shell.dual_focus.rail, cx);
            shell.keyboard.context = flea::keys::Context::Rail;
        });
        cx.run_until_parked_with_frame();
    } else {
        cx.simulate_keystrokes("shift-tab");
    }
    shell.update_in(cx, |shell, window, cx| {
        assert_eq!(
            shell.focus_view(window, cx),
            if rail { "rail" } else { "chrome" }
        );
    });
}

#[gpui::test]
fn loop4_refresh_toolbar_and_rail_route_pane_shortcuts(cx: &mut TestAppContext) {
    for rail in [false, true] {
        for key in ["/", ";", "ctrl-f", "ctrl-z", "f3"] {
            let (shell, mut cx) = ready(cx, "default");
            focus_chrome_or_rail(&shell, &mut cx, rail);
            let _ = sent();
            cx.simulate_keystrokes(key);
            shell.update_in(&mut cx, |shell, window, _| {
                let host = shell.panes[0].as_ref().unwrap();
                match key {
                    "/" => assert!(host.filter.owner.typing()),
                    ";" => assert!(host.jump.owner.typing()),
                    "ctrl-f" => assert!(host.search.owner.typing()),
                    "ctrl-z" => assert!(sent().iter().any(|line| line.contains(r#""c":"undo""#))),
                    "f3" => assert!(shell.view == View::Dual || shell.dual_pending),
                    _ => unreachable!(),
                }
                if matches!(key, "/" | ";" | "ctrl-f") {
                    assert!(shell.focus.is_focused(window));
                }
            });
        }
    }
}

#[gpui::test]
fn loop4_refresh_chrome_arrows_stay_on_the_focused_control(cx: &mut TestAppContext) {
    let (shell, mut cx) = ready(cx, "default");
    for rail in [false, true] {
        if !rail {
            focus_chrome_or_rail(&shell, &mut cx, false);
        } else {
            focus_chrome_or_rail(&shell, &mut cx, true);
        }
        let cursor = shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor);
        cx.simulate_keystrokes(if rail { "down up" } else { "left right" });
        shell.update_in(&mut cx, |shell, window, cx| {
            assert_eq!(
                shell.focus_view(window, cx),
                if rail { "rail" } else { "chrome" }
            );
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, cursor);
        });
    }
}
