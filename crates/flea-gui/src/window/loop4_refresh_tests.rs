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
