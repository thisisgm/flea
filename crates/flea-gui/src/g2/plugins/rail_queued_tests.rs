//! What the user does between a plugin row's key press and the activation the next draw defers.
use super::{rail_activation_tests::*, rail_handoff_tests::*, rail_place_fixture::*};
use crate::{state::Shell, tabs::bar::Hit, window::navigate::Step};
use gpui::{App, Entity, Keystroke, TestAppContext, VisualTestContext, Window};
use std::rc::Rc;

pub(super) fn press(key: &'static str, window: &mut Window, cx: &mut App) {
    window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
}

/// An active production-wired window with the keyboard on its local plugin row or on its unmounted remote one.
pub(super) fn focused(
    remote_row: bool,
    cx: &mut TestAppContext,
) -> (Fixture, Entity<Shell>, Rc<Mounts>, VisualTestContext) {
    let (mut fixture, shell, mounts, mut cx) = remote(cx);
    if !remote_row {
        opens(&mut fixture, PHOTOS, &mut cx);
    }
    focus_row(&shell, ROW, &mut cx);
    (fixture, shell, mounts, cx)
}

/// Return on the row, the draw that defers its activation when `drawn`, then `meanwhile`, all before that activation runs.
fn enter_then(
    drawn: bool,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    meanwhile: impl FnOnce(&Entity<Shell>, &mut Window, &mut App),
) {
    let before = place(shell, 0, cx);
    enter_then_at(drawn, &before, shell, cx, meanwhile);
}

/// The same, where `meanwhile` leaves the pane at `at`.
pub(super) fn enter_then_at(
    drawn: bool,
    at: &str,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    meanwhile: impl FnOnce(&Entity<Shell>, &mut Window, &mut App),
) {
    cx.update(|window, cx| {
        press("enter", window, cx);
        if drawn {
            window.refresh();
            window.draw(cx);
        }
        meanwhile(shell, window, cx);
        let host = shell.read(cx).panes[0].as_ref().unwrap();
        assert_eq!(host.pane.place(), at, "the activation still waits");
    });
    frame(cx);
}

/// The folder a row opens, once its mount answered.
pub(super) fn opened(
    remote_row: bool,
    shell: &Entity<Shell>,
    mounts: &Mounts,
    cx: &mut VisualTestContext,
) -> bool {
    if remote_row {
        finish(mounts, cx);
    }
    place(shell, 0, cx) == if remote_row { REMOTE } else { PHOTOS }
}

#[gpui::test]
fn plugin_rail_queued_open_never_runs_in_the_tab_switched_to(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
            // Both tabs show the same folder, so only the tab tells them apart.
            cx.update(|window, cx| {
                shell.update(cx, |s, cx| s.open_tab(0, "/files".into(), window, cx));
            });
            focus_row(&shell, ROW, &mut cx);
            enter_then(drawn, &shell, &mut cx, |shell, window, cx| {
                shell.update(cx, |s, cx| {
                    let asked = s.active_tab_identity(0);
                    s.tab_tap_hit(Hit::Tab(0), false, window, cx);
                    assert_ne!(s.active_tab_identity(0), asked, "the other tab is shown");
                    assert!(s.dual_focus.rail.contains_focused(window, cx));
                });
            });
            let case = format!("remote_row={remote_row} drawn={drawn}");
            if mounts.mounting() {
                finish(&mounts, &mut cx);
            }
            assert_eq!(place(&shell, 0, &mut cx), "/files", "{case}");
            assert!(on_rail(&shell, &mut cx), "{case}");
            // The row still works in the tab shown now.
            press_key(&shell, ROW, "enter", &mut cx);
            assert!(opened(remote_row, &shell, &mounts, &mut cx), "{case}");
            assert!(!on_rail(&shell, &mut cx), "{case}");
        }
    }
}

#[gpui::test]
fn plugin_rail_queued_open_still_hands_over_after_the_folder_is_read_again(
    cx: &mut TestAppContext,
) {
    for remote_row in [false, true] {
        let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
        enter_then(true, &shell, &mut cx, |shell, window, cx| {
            shell.update(cx, |s, cx| {
                s.step(0, Step::Refresh(None), window, cx).unwrap();
                s.tabs_changed(window, cx);
            });
        });
        assert!(opened(remote_row, &shell, &mounts, &mut cx), "{remote_row}");
        assert!(!on_rail(&shell, &mut cx), "remote_row={remote_row}");
    }
}

#[gpui::test]
fn plugin_rail_queued_open_leaves_the_keyboard_to_a_walk_or_a_focus_that_returned(
    cx: &mut TestAppContext,
) {
    for remote_row in [false, true] {
        for keys in [&["up"][..], &["tab", "shift-tab"], &["shift-tab", "tab"]] {
            let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
            enter_then(true, &shell, &mut cx, |shell, window, cx| {
                for key in keys {
                    press(key, window, cx);
                }
                let rail = &shell.read(cx).dual_focus.rail;
                assert!(rail.contains_focused(window, cx), "{keys:?} end there");
            });
            assert!(opened(remote_row, &shell, &mounts, &mut cx), "{keys:?}");
            assert!(on_rail(&shell, &mut cx), "remote_row={remote_row} {keys:?}");
        }
    }
}

/// The test platform reports a deactivation in its own task, after any queued activation, so its handler runs here by name.
#[gpui::test]
fn plugin_rail_queued_open_leaves_the_keyboard_after_a_blur(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
        enter_then(true, &shell, &mut cx, |shell, _, cx| {
            shell.update(cx, |s, _| s.keep_rail_keyboard());
        });
        assert!(opened(remote_row, &shell, &mounts, &mut cx), "{remote_row}");
        assert!(on_rail(&shell, &mut cx), "remote_row={remote_row}");
    }
}

#[gpui::test]
fn plugin_rail_window_blur_ends_the_newest_key_press(cx: &mut TestAppContext) {
    let (_fixture, shell, _mounts, mut cx) = focused(true, cx);
    cx.simulate_keystrokes("enter");
    frame(&mut cx);
    let hands = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let s = shell.read(cx);
            let choice = s.rail.as_ref().unwrap().focus_choice;
            s.rail_hands_keyboard(0, choice, window, cx)
        })
    };
    assert!(hands(&mut cx));
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    frame(&mut cx);
    assert!(on_rail(&shell, &mut cx));
    assert!(!hands(&mut cx));
}

#[gpui::test]
fn plugin_rail_queued_open_leaves_the_path_editor_its_keyboard(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
            // What a click on the path bar runs.
            enter_then(drawn, &shell, &mut cx, |shell, window, cx| {
                shell.update(cx, |s, cx| {
                    s.chrome_action("pathBar", window, cx);
                    assert!(s.path_holds_keyboard(window, cx));
                });
            });
            let case = format!("remote_row={remote_row} drawn={drawn}");
            assert!(opened(remote_row, &shell, &mounts, &mut cx), "{case}");
            let editing = cx.update(|window, cx| shell.read(cx).path_holds_keyboard(window, cx));
            assert!(editing, "{case}");
        }
    }
}
