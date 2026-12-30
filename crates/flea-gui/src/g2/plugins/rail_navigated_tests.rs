//! A navigation the user makes between a plugin row's key press and the activation the next draw defers.
use super::{rail_activation_tests::*, rail_handoff_tests::*, rail_queued_tests::*};
use crate::{
    state::{tests::shell_with, Shell},
    window::{
        dispatch::{test_shell::land, Order},
        input::ActionEvent,
        navigate::Step,
        startup::View,
    },
};
use flea::keys::Context;
use gpui::{
    point, px, App, Entity, Modifiers, MouseButton, MouseDownEvent, NavigationDirection,
    PlatformInput, TestAppContext, VisualTestContext, Window,
};

/// One press of a mouse side button over the listing, against the frame already drawn.
pub(super) fn side_button(direction: NavigationDirection, window: &mut Window, cx: &mut App) {
    let press = MouseDownEvent {
        button: MouseButton::Navigate(direction),
        position: point(px(550.), px(350.)),
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(press), cx);
}

fn action(action: &'static str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    let event = ActionEvent::bare(action, Context::Listing);
    shell.update(cx, |s, cx| s.dispatch(Order::Action(event), window, cx));
}

/// The left pane's listing of `path` answers, so nothing is left loading there.
fn settle(shell: &Entity<Shell>, path: &str, cx: &mut VisualTestContext) {
    let listing = shell.read_with(cx, |s, _| {
        s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    land(shell, cx, path, Vec::new(), listing);
    shell.read_with(cx, |s, _| {
        let pane = &s.panes[0].as_ref().unwrap().pane;
        assert_eq!((pane.path(), pane.busy()), (path, false));
    });
}

/// Mounts Trash, and opens it over the left pane when `open`.
pub(super) fn trash(open: bool, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            // The real monitor's thread would wake this executor from outside the test.
            s.mount_trash(window, cx);
            let pane = s.trash.as_ref().unwrap().pane.clone();
            pane.update(cx, |pane, _| pane.monitor_start = None);
            if open {
                s.trash_action("openTrash", window, cx);
            }
        })
    });
}

/// /files is settled with no history behind it, or with /files/beta ahead of it.
pub(super) fn settled(ahead: bool, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settle(shell, "/files", cx);
    if ahead {
        step(shell, Step::OpenPlace("/files/beta".into()), cx);
        settle(shell, "/files/beta", cx);
        step(shell, Step::Back, cx);
        settle(shell, "/files", cx);
    }
    focus_row(shell, ROW, cx);
}

#[gpui::test]
fn plugin_rail_queued_open_yields_to_a_newer_back_or_forward(cx: &mut TestAppContext) {
    use NavigationDirection::{Back, Forward};
    type Go = fn(&Entity<Shell>, &mut Window, &mut App);
    let ways: [(&str, &str, Go); 5] = [
        ("mouse back", "/", |_, window, cx| {
            side_button(Back, window, cx)
        }),
        ("mouse forward", "/files/beta", |_, window, cx| {
            side_button(Forward, window, cx)
        }),
        ("history back", "/files/beta", |shell, window, cx| {
            action("historyBack", shell, window, cx)
        }),
        ("history forward", "/files/beta", |shell, window, cx| {
            action("historyForward", shell, window, cx)
        }),
        ("parent", "/", |shell, window, cx| {
            action("parent", shell, window, cx)
        }),
    ];
    for remote_row in [false, true] {
        for drawn in [false, true] {
            for (way, to, go) in ways {
                let case = format!("remote_row={remote_row} drawn={drawn} {way}");
                let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
                settled(way.ends_with("forward"), &shell, &mut cx);
                if way == "history back" {
                    step(&shell, Step::OpenPlace("/files/beta".into()), &mut cx);
                    settle(&shell, "/files/beta", &mut cx);
                    step(&shell, Step::OpenPlace("/files".into()), &mut cx);
                    settle(&shell, "/files", &mut cx);
                    focus_row(&shell, ROW, &mut cx);
                }
                enter_then_at(drawn, to, &shell, &mut cx, |shell, window, cx| {
                    go(shell, window, cx);
                    let rail = &shell.read(cx).dual_focus.rail;
                    assert!(rail.contains_focused(window, cx), "{case}");
                });
                assert!(!mounts.mounting(), "{case} starts no mount");
                assert_eq!(place(&shell, 0, &mut cx), to, "{case}");
                assert!(on_rail(&shell, &mut cx), "{case}");
                // The row still works from the folder shown now.
                press_key(&shell, ROW, "enter", &mut cx);
                assert!(opened(remote_row, &shell, &mounts, &mut cx), "{case}");
                assert!(!on_rail(&shell, &mut cx), "{case}");
            }
        }
    }
}

#[gpui::test]
fn plugin_rail_queued_open_yields_to_the_chrome_back(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
        settled(false, &shell, &mut cx);
        enter_then_at(true, "/", &shell, &mut cx, |shell, window, cx| {
            shell.update(cx, |s, cx| s.chrome_action("up", window, cx));
        });
        assert!(!mounts.mounting(), "remote_row={remote_row}");
        assert_eq!(place(&shell, 0, &mut cx), "/", "remote_row={remote_row}");
    }
}

#[gpui::test]
fn plugin_rail_queued_open_yields_to_a_back_that_closes_the_trash(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
        settled(false, &shell, &mut cx);
        trash(true, &shell, &mut cx);
        focus_row(&shell, ROW, &mut cx);
        enter_then_at(true, "/files", &shell, &mut cx, |shell, window, cx| {
            assert!(shell.read(cx).trash_opened(cx));
            side_button(NavigationDirection::Back, window, cx);
            assert!(!shell.read(cx).trash_opened(cx));
        });
        assert!(!mounts.mounting(), "remote_row={remote_row}");
        assert_eq!(
            place(&shell, 0, &mut cx),
            "/files",
            "remote_row={remote_row}"
        );
    }
}

/// A Back with nowhere to go, a re-read of the folder and an older open that lands late are no newer choice.
#[gpui::test]
fn plugin_rail_queued_open_outlasts_what_is_no_newer_navigation(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            let case = format!("remote_row={remote_row} drawn={drawn}");
            let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
            settled(false, &shell, &mut cx);
            enter_then_at(drawn, "/files", &shell, &mut cx, |shell, window, cx| {
                side_button(NavigationDirection::Forward, window, cx);
                let asked = |cx: &App| shell.read(cx).panes[0].as_ref().unwrap().pane.list_requests;
                let before = asked(cx);
                action("reload", shell, window, cx);
                assert_eq!(asked(cx), before + 1, "{case} lists the folder again");
            });
            assert!(
                opened(remote_row, &shell, &mounts, &mut cx),
                "{case} re-read"
            );
            assert!(!on_rail(&shell, &mut cx), "{case} re-read");

            let (_fixture, shell, mounts, mut cx) = focused(remote_row, &mut cx);
            settled(false, &shell, &mut cx);
            enter_then_at(drawn, "/older", &shell, &mut cx, |shell, window, cx| {
                shell.update(cx, |s, cx| {
                    s.network_landing(0, |s| s.open_rail_place(0, "/older", window, cx))
                });
            });
            assert!(
                opened(remote_row, &shell, &mounts, &mut cx),
                "{case} landing"
            );
            assert!(!on_rail(&shell, &mut cx), "{case} landing");
        }
    }
}

#[gpui::test]
fn plugin_rail_queued_open_ignores_a_back_in_the_other_pane(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            let case = format!("remote_row={remote_row} drawn={drawn}");
            let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
            settled(false, &shell, &mut cx);
            let (right, _requests) = crate::backend::Backend::test_lines();
            shell.update(&mut cx, |s, cx| {
                s.panes[1] = shell_with(right, cx).panes[0].take();
                s.view = View::Dual;
            });
            focus_row(&shell, ROW, &mut cx);
            enter_then_at(drawn, "/files", &shell, &mut cx, |shell, window, cx| {
                shell.update(cx, |s, _| s.focus_side = 1);
                side_button(NavigationDirection::Back, window, cx);
            });
            assert_eq!(place(&shell, 1, &mut cx), "/", "{case}");
            assert!(opened(remote_row, &shell, &mounts, &mut cx), "{case}");
        }
    }
}
