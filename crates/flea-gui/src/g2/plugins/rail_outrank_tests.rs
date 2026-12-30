//! What outranks a late mount before any new folder is listed: Recent, an open search, and Tab away and back in one frame.
use super::{rail_activation_tests::*, rail_handoff_tests::*, rail_place_fixture::*};
use crate::{
    g2::network_shares::mount::Effect,
    state::{tests::shell_with, Shell},
    window::{dispatch::test_shell::land, navigate::Step, rail::OpenClaim, startup::View},
};
use flea::{
    keys::sequence::Seat,
    ui_logic_rail_places::{order::recent_entry, rail::RailEntry},
};
use gpui::{
    App, Entity, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, TestAppContext, VisualContext, VisualTestContext, Window,
};

pub(super) const RECENT: &str = "Recent";

pub(super) fn add_recent(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let row = RailEntry {
        label: RECENT.into(),
        ..recent_entry()
    };
    add_row(shell, row, cx);
}

pub(super) fn in_recent(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().recent.on)
}

/// Lands the listing the pane last asked for, so it is settled.
fn settle(shell: &Entity<Shell>, path: &str, cx: &mut VisualTestContext) {
    let listing = shell.read_with(cx, |s, _| {
        s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    land(shell, cx, path, Vec::new(), listing);
    let busy = shell.read_with(cx, |s, _| s.panes[0].as_ref().unwrap().pane.busy());
    assert!(!busy, "{path} is settled");
}

/// One left click with no frame drawn between its press and its release.
fn click_now(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let down = MouseDownEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..MouseDownEvent::default()
    };
    window.dispatch_event(PlatformInput::MouseDown(down), cx);
    let up = MouseUpEvent {
        button: MouseButton::Left,
        position,
        click_count: 1,
        ..MouseUpEvent::default()
    };
    window.dispatch_event(PlatformInput::MouseUp(up), cx);
}

/// The reply that opens the share the keyboard now waits for, handed to the window in place of its children's answers.
fn mounted(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Effect {
    let claim = shell.read_with(cx, |s, _| s.rail.as_ref().unwrap().focus_on_open);
    let Some(OpenClaim::Network { origin, .. }) = claim else {
        panic!("the keyboard open claims its landing: {claim:?}");
    };
    Effect::Open {
        path: REMOTE.into(),
        uri: "sftp://fixture/share".into(),
        label: ROW.into(),
        origin,
    }
}

#[gpui::test]
fn plugin_rail_late_mount_yields_to_recent_opened_from_the_root(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    step(&shell, Step::OpenPlace("/".into()), &mut cx);
    settle(&shell, "/", &mut cx);
    add_recent(&shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    click(&shell, RECENT, &mut cx);
    assert!(in_recent(&shell, &mut cx), "the history arrived");
    finish(&mounts, &mut cx);
    assert!(
        in_recent(&shell, &mut cx),
        "Recent outranks the older mount"
    );
    assert_eq!(place(&shell, 0, &mut cx), "/");
    assert!(on_rail(&shell, &mut cx), "the late mount takes no keyboard");
}

#[gpui::test]
fn plugin_rail_mount_landing_before_the_history_yields_to_recent(cx: &mut TestAppContext) {
    let (_fixture, shell, _mounts, mut cx) = remote(cx);
    add_recent(&shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    let mounted = mounted(&shell, &mut cx);
    let position = centre(&shell, RECENT, &mut cx);
    cx.simulate_mouse_move(position, None, Modifiers::none());
    // Nothing below runs the executor until the frame, so the history read stays out.
    cx.update(|window, cx| click_now(position, window, cx));
    cx.update(|window, cx| shell.update(cx, |s, cx| s.network_service(&mounted, window, cx)));
    assert!(!in_recent(&shell, &mut cx), "the history is still out");
    assert_eq!(
        place(&shell, 0, &mut cx),
        "/files",
        "the mount opened nothing"
    );
    cx.run_until_parked();
    frame(&mut cx);
    assert!(in_recent(&shell, &mut cx), "the history still opens");
    assert!(on_rail(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_late_mount_takes_no_keyboard_after_a_click_on_the_open_recent(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    add_recent(&shell, &mut cx);
    click(&shell, RECENT, &mut cx);
    settle(&shell, "/", &mut cx);
    assert!(in_recent(&shell, &mut cx));
    add_recent(&shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    let claim = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| s.rail.as_ref().unwrap().focus_on_open)
    };
    assert!(matches!(claim(&mut cx), Some(OpenClaim::Network { .. })));
    click(&shell, RECENT, &mut cx);
    assert_eq!(claim(&mut cx), None, "the click ends the claim at once");
    finish(&mounts, &mut cx);
    assert!(in_recent(&shell, &mut cx));
    assert!(on_rail(&shell, &mut cx), "the click owns the keyboard");
}

/// A watcher or a refresh reads the history again without the user choosing Recent.
#[gpui::test]
fn plugin_rail_late_mount_still_opens_after_the_history_is_read_again(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    add_recent(&shell, &mut cx);
    click(&shell, RECENT, &mut cx);
    settle(&shell, "/", &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    step(&shell, Step::Reread, &mut cx);
    assert!(in_recent(&shell, &mut cx));
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert!(!in_recent(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_late_mount_leaves_an_open_search_alone(cx: &mut TestAppContext) {
    for query in ["", "a"] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        settle(&shell, "/files", &mut cx);
        press_key(&shell, ROW, "enter", &mut cx);
        cx.simulate_keystrokes("escape");
        frame(&mut cx);
        cx.simulate_keystrokes("f");
        cx.simulate_input(query);
        frame(&mut cx);
        let typing = |cx: &mut VisualTestContext| {
            shell.read_with(cx, |s, _| {
                let owner = &s.panes[0].as_ref().unwrap().search.owner;
                owner.typing().then(|| owner.session.query.clone())
            })
        };
        assert_eq!(typing(&mut cx).as_deref(), Some(query), "the strip is open");
        finish(&mounts, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), "/files", "query {query:?}");
        assert_eq!(
            typing(&mut cx).as_deref(),
            Some(query),
            "the strip stays open"
        );
    }
}

/// Focus out is reported by comparing drawn frames, so a round trip between two draws is never reported.
#[gpui::test]
fn plugin_rail_focus_that_left_and_returned_in_one_frame_keeps_the_keyboard(
    cx: &mut TestAppContext,
) {
    let walks = [
        ("focusPrevious", "focusNext"),
        ("focusNext", "focusPrevious"),
    ];
    for dual in [false, true] {
        for (leave, back) in walks {
            let (_fixture, shell, mounts, mut cx) = remote(cx);
            if dual {
                let (right, _requests) = crate::backend::Backend::test_lines();
                shell.update(&mut cx, |s, cx| {
                    s.panes[1] = shell_with(right, cx).panes[0].take();
                    s.view = View::Dual;
                });
                frame(&mut cx);
            }
            press_key(&shell, ROW, "enter", &mut cx);
            cx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    for (action, held) in [(leave, false), (back, true)] {
                        s.run_key_action(action, Seat::default(), false, false, window, cx);
                        let rail = s.dual_focus.rail.contains_focused(window, cx);
                        assert_eq!(rail, held, "{action}, dual={dual}");
                    }
                })
            });
            frame(&mut cx);
            finish(&mounts, &mut cx);
            assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the mount still opens");
            assert!(on_rail(&shell, &mut cx), "{leave} then {back}, dual={dual}");
        }
    }
}

/// The queued open reaches the network service only at a draw, after the click already moved the pane on.
#[gpui::test]
fn plugin_rail_enter_then_a_recent_click_before_the_draw_opens_only_recent(
    cx: &mut TestAppContext,
) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    settle(&shell, "/files", &mut cx);
    add_recent(&shell, &mut cx);
    focus_row(&shell, ROW, &mut cx);
    let position = centre(&shell, RECENT, &mut cx);
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.update(|window, cx| {
        window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx);
        click_now(position, window, cx);
    });
    cx.run_until_parked();
    frame(&mut cx);
    assert!(!mounts.mounting(), "the older row asks for no mount");
    assert!(in_recent(&shell, &mut cx), "the later click stands");
    assert!(on_rail(&shell, &mut cx), "a click moves no keyboard");
}

/// The keyboard stays on the rail until the mount it asked for opens; the older history shows its list and moves nothing.
#[gpui::test]
fn plugin_rail_a_recent_click_then_enter_before_the_draw_opens_the_mount(cx: &mut TestAppContext) {
    for opens in [true, false] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        cx.replace_root_view(|_, _| crate::window::root::Root {
            shell: shell.clone(),
        });
        settle(&shell, "/files", &mut cx);
        add_recent(&shell, &mut cx);
        focus_row(&shell, ROW, &mut cx);
        let (position, row) = (centre(&shell, RECENT, &mut cx), index(&shell, ROW, &mut cx));
        cx.simulate_mouse_move(position, None, Modifiers::none());
        cx.update(|window, cx| {
            click_now(position, window, cx);
            // A dispatched key would draw the click first, so Enter reaches the rail as its action.
            let places = shell.read(cx).rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| {
                places.set_cursor(row, cx);
                places.key_action("open", cx);
            });
        });
        cx.run_until_parked();
        frame(&mut cx);
        assert!(
            in_recent(&shell, &mut cx),
            "the history opens while the mount is out"
        );
        assert!(
            on_rail(&shell, &mut cx),
            "the older history moves no keyboard"
        );
        if opens {
            finish(&mounts, &mut cx);
            assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the later row stands");
            assert!(!in_recent(&shell, &mut cx));
            assert!(
                !on_rail(&shell, &mut cx),
                "Enter hands the keyboard to the list"
            );
        } else {
            mounts.exit("mount", 1, "", &mut cx);
            mounts.exit("info", 1, "", &mut cx);
            frame(&mut cx);
            // The failure offers its card, and leaving the card returns the keyboard to where the mount was asked.
            cx.simulate_keystrokes("escape");
            frame(&mut cx);
            assert!(in_recent(&shell, &mut cx), "a failed mount opens nothing");
            assert!(on_rail(&shell, &mut cx), "a failed mount moves no keyboard");
        }
    }
}

/// The mount answers after the click and before its draw, once the click's own events are out or while they still wait.
#[gpui::test]
fn plugin_rail_mount_landing_before_a_built_in_click_is_drawn_moves_no_keyboard(
    cx: &mut TestAppContext,
) {
    for events_out in [true, false] {
        let (_fixture, shell, _mounts, mut cx) = remote(cx);
        settle(&shell, "/files", &mut cx);
        add_built_in(&shell, &mut cx);
        press_key(&shell, ROW, "enter", &mut cx);
        let (mounted, window_shell) = (mounted(&shell, &mut cx), shell.clone());
        let reply = move |window: &mut Window, cx: &mut App| {
            window_shell.update(cx, |s, cx| {
                s.network_service(&mounted, window, cx);
                assert_eq!(s.panes[0].as_ref().unwrap().pane.place(), REMOTE);
                let rail = s.dual_focus.rail.contains_focused(window, cx);
                assert!(rail, "the click owns the keyboard, events_out={events_out}");
            })
        };
        let position = centre(&shell, "Built in", &mut cx);
        cx.simulate_mouse_move(position, None, Modifiers::none());
        cx.update(|window, cx| {
            click_now(position, window, cx);
            // The end of an update draws the window, so a reply in an update of its own would come after the draw.
            if events_out {
                window.defer(cx, reply);
            } else {
                reply(window, cx);
            }
        });
        frame(&mut cx);
        assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "the later click stands");
        assert!(on_rail(&shell, &mut cx), "events_out={events_out}");
    }
}

#[path = "rail_outrank_tests_enter_then_pointer.rs"]
mod enter_then_pointer;
