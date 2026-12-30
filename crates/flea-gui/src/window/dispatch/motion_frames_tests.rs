//! NO-MOTION's frame gate: with motion off, an action schedules at most the one frame that draws its end state.
use super::{
    super::test_shell::{land, row, set_cursor},
    opened,
};
use crate::{state::Shell, window::u07_tests::read};
use gpui::{
    point, px, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ScrollDelta,
    ScrollEvent, TestAppContext, VisualTestContext,
};
use std::time::Duration;

/// Two seconds of 60 Hz frames, longer than any Flea motion.
const LIMIT: usize = 120;
/// The one frame a closing card asks for so its host sees it gone; every other action draws its end state at once.
const OFF_MOST: usize = 1;

/// Frames scheduled in two seconds after an action; the whole span runs, since a surface opens after its first frame.
fn scheduled(cx: &mut VisualTestContext) -> usize {
    let mut frames = 0;
    for _ in 0..LIMIT {
        cx.run_until_parked();
        // A draw with nothing invalidated reuses the last frame, so each frame re-renders the whole window.
        let asked = cx.update(|window, cx| {
            window.refresh();
            window.draw(cx);
            window.run_next_frame_callbacks(cx)
        });
        if asked > 0 {
            frames += 1;
        }
        cx.advance_clock(Duration::from_millis(16));
    }
    frames
}

fn right_click(cx: &mut VisualTestContext, x: f32, y: f32) {
    let position = point(px(x), px(y));
    let modifiers = Modifiers::none();
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Right,
        modifiers,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Right,
        modifiers,
        click_count: 1,
    });
}

fn wheel(cx: &mut VisualTestContext) {
    let position = point(px(300.), px(300.));
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Lines(point(0., -3.)),
        ..Default::default()
    });
}

/// What the window shows after an action: the menu, Quick Look and Settings, each open or not.
fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [bool; 3] {
    ["contextMenuVisible", "previewOpen", "settingsOpen"]
        .map(|name| read(shell, cx, name, &[]) == "true")
}

type Count = (&'static str, usize, [bool; 3]);
type Step = fn(&Entity<Shell>, &mut VisualTestContext);

fn menu(_: &Entity<Shell>, cx: &mut VisualTestContext) {
    right_click(cx, 600., 350.);
}
fn escape(_: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
}
fn look(_: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("space");
}
fn settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.open_settings(window, cx)));
}
fn none(_: &Entity<Shell>, _: &mut VisualTestContext) {}

/// Name, setup, action and listing rows; a short listing leaves ground under the pointer for the background menu.
const ACTIONS: [(&str, Step, Step, usize); 10] = [
    ("menu open", none, menu, 4),
    ("menu close", menu, escape, 4),
    (
        "view switch",
        none,
        |_, cx| cx.simulate_keystrokes("ctrl-2"),
        200,
    ),
    (
        "view back",
        |_, cx| cx.simulate_keystrokes("ctrl-2"),
        |_, cx| cx.simulate_keystrokes("ctrl-1"),
        200,
    ),
    ("quick look open", none, look, 200),
    ("quick look close", look, escape, 200),
    ("settings open", none, settings, 200),
    ("settings close", settings, escape, 200),
    ("wheel notch", none, |_, cx| wheel(cx), 200),
    (
        "page down",
        none,
        |_, cx| cx.simulate_keystrokes("pagedown"),
        200,
    ),
];

/// Each action's scheduled frames and what it left shown, each in a fresh window, with the switch set as `off` says.
fn counts(cx: &mut TestAppContext, off: bool) -> Vec<Count> {
    let mut out = Vec::new();
    for (name, before, action, rows) in ACTIONS {
        let (shell, mut cx, _requests) = opened(cx);
        let listing = (0..rows)
            .map(|i| row(&format!("row-{i:03}"), i % 7 == 0))
            .collect();
        land(&shell, &mut cx, "/files", listing, 1);
        cx.update(|_, cx| cx.set_reduce_motion(off));
        set_cursor(&shell, &mut cx, 1);
        if out.is_empty() {
            let rest = scheduled(&mut cx);
            out.push(("rest", rest, shown(&shell, &mut cx)));
        }
        before(&shell, &mut cx);
        scheduled(&mut cx);
        action(&shell, &mut cx);
        let frames = scheduled(&mut cx);
        out.push((name, frames, shown(&shell, &mut cx)));
        shell_quit(&shell, &mut cx);
    }
    out
}

/// The surface each opening action must have left shown, so the gate never passes on an action that did nothing.
fn opened_what(out: &[Count]) {
    for (action, _, [menu, look, settings]) in out {
        match *action {
            "menu open" => assert!(menu, "{out:?}"),
            "quick look open" => assert!(look, "{out:?}"),
            "settings open" => assert!(settings, "{out:?}"),
            "menu close" => assert!(!menu, "{out:?}"),
            "quick look close" => assert!(!look, "{out:?}"),
            "settings close" => assert!(!settings, "{out:?}"),
            _ => {}
        }
    }
}

fn shell_quit(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn motion_off_schedules_only_the_end_frame_for_every_action(cx: &mut TestAppContext) {
    let off = counts(cx, true);
    for (action, frames, shown) in &off {
        println!("MOTION_FRAMES off {action} {frames} {shown:?}");
    }
    opened_what(&off);
    let over: Vec<_> = off
        .iter()
        .filter(|(_, frames, _)| *frames > OFF_MOST)
        .collect();
    assert!(
        over.is_empty(),
        "actions that still schedule motion frames with motion off: {over:?}"
    );
}

#[gpui::test]
fn motion_on_snaps_cards_and_keeps_wheel_physics(cx: &mut TestAppContext) {
    let on = counts(cx, false);
    for (action, frames, shown) in &on {
        println!("MOTION_FRAMES on {action} {frames} {shown:?}");
    }
    opened_what(&on);
    for (action, frames, _) in &on {
        match *action {
            "menu open" | "menu close" | "quick look open" | "quick look close"
            | "settings open" | "settings close" => {
                assert_eq!(*frames, 0, "{action} has no motion frames");
            }
            "wheel notch" => assert!(*frames > OFF_MOST, "the wheel glide remains active"),
            _ => {}
        }
    }
}
