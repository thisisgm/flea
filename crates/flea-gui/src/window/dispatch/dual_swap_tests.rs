//! Shift+F3 swaps the two Dual panes' folders through the real key path, and stays quiet everywhere else.
use super::super::test_shell::{asked_on, land, land_on, open_with, row, sent};
use super::home;
use crate::{
    backend::Event,
    navigation::history::{Entry, History},
    state::Shell,
    window::{navigate::Step, startup::View},
};
use flea::keys::{self, Frontend, PRESETS};
use gpui::{Entity, TestAppContext, VisualTestContext};

#[path = "dual_panes_tests.rs"]
mod panes;
#[path = "dual_swap_places_tests.rs"]
mod places;
#[path = "dual_swap_race_tests.rs"]
mod race;
#[path = "dual_swap_undo_tests.rs"]
mod undo;

const KEY: &str = "shift-f3";

fn step(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, step: Step) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.step(side, step, window, cx).expect("the step runs");
        })
    });
}

// The step out of a folder left on its first row, drawn at the viewport's top.
fn at_top(folder: &str) -> Entry {
    Entry {
        line: Some(0.),
        ..Entry::new(folder, "a", 0)
    }
}

fn asked(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [String; 2] {
    [asked_on(shell, cx, 0), asked_on(shell, cx, 1)]
}

// The folder `side` asked for answers with one row and is drawn.
fn lands(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    let next = shell.read_with(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.greatest_listing + 1
    });
    land_on(shell, cx, side, path, vec![row("a", false)], 1, next);
}

// An answer nothing waits for any more, so nothing has to be drawn from it.
fn late(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, path: &str) {
    let listing = shell.read_with(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().pane.greatest_listing + 1
    });
    let listed = flea::protocol::Reply::Listed {
        path: path.into(),
        total: 1,
    };
    let rows = flea::protocol::Reply::Rows {
        start: 0,
        rows: vec![row("late", false)],
        listing,
    };
    says(shell, cx, side, Event::Reply(listed));
    says(shell, cx, side, Event::Reply(rows));
}

// The folders the panes asked their backends to list since the last call.
fn listed() -> Vec<String> {
    let lines = sent().into_iter();
    lines
        .filter(|line| flea::json::field_str(line, "c").as_deref() == Some("list"))
        .filter_map(|line| flea::json::field_str(&line, "path"))
        .collect()
}

fn back(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> Vec<Entry> {
    shell.read_with(cx, |shell, _| {
        let history = &shell.panes[side].as_ref().unwrap().nav.history;
        assert!(history.forward.is_empty(), "nothing to go forward to");
        history.back.clone()
    })
}

// Both whole histories, the Forward stacks included.
fn stacks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [History; 2] {
    shell.read_with(cx, |shell, _| {
        [0, 1].map(|side| shell.panes[side].as_ref().unwrap().nav.history.clone())
    })
}

fn swapping(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |shell, _| {
        let swap = shell.dual_focus.swap.as_ref();
        swap.is_some_and(|swap| swap.moving())
    })
}

// The session last written, which a restart would open.
fn saved(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| shell.dual_written.clone().unwrap())
}

fn says(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, event: Event) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.receive(side, event, window, cx)));
    cx.run_until_parked();
}

fn refuses(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    let event = Event::Refused {
        operation: "scan".into(),
        path: asked_on(shell, cx, side),
        message: "No such file or directory".into(),
        mode: 0,
    };
    says(shell, cx, side, event);
}

// Dual with `left` and `right` listed and drawn, the keyboard on `side`.
fn dual(
    cx: &mut TestAppContext,
    preset: &str,
    [left, right]: [&str; 2],
    side: usize,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_with(cx, &format!(r#""keys":"{preset}","view":"dual""#), None);
    settled(&shell, &mut cx, [left, right], side);
    (shell, cx)
}

fn settled(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    [left, right]: [&str; 2],
    side: usize,
) {
    land(shell, cx, "/files", home(), 1);
    let start = asked_on(shell, cx, 1);
    land_on(shell, cx, 1, &start, home(), 4, 1);
    for (side, path) in [(0, left), (1, right)] {
        if asked_on(shell, cx, side) != path {
            step(shell, cx, side, Step::Open(path.into()));
            lands(shell, cx, side, path);
        }
    }
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.view, View::Dual);
            shell.focus_pane(side, cx);
            window.focus(&shell.focus, cx);
        })
    });
    cx.run_until_parked();
    sent();
}

fn focused_on(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        assert_eq!(shell.view, View::Dual);
        assert_eq!(shell.focus_side, side, "the active pane stays active");
        assert_eq!(
            shell.focus_view(window, cx),
            "list",
            "its list keeps the keys"
        );
    });
}

#[gpui::test]
fn the_key_swaps_both_folders_in_every_preset(cx: &mut TestAppContext) {
    for (preset, side) in PRESETS.into_iter().zip([0, 1, 0, 1]) {
        let (shell, mut cx) = dual(cx, preset, ["/left", "/right"], side);
        cx.simulate_keystrokes(KEY);
        assert_eq!(listed(), ["/right"], "{preset}: only the left pane asks");
        assert_eq!(asked(&shell, &mut cx), ["/right", "/right"], "{preset}");
        lands(&shell, &mut cx, 0, "/right");
        assert_eq!(listed(), ["/left"], "{preset}: then the right one");
        lands(&shell, &mut cx, 1, "/left");
        assert_eq!(asked(&shell, &mut cx), ["/right", "/left"], "{preset}");
        assert!(
            !swapping(&shell, &mut cx),
            "{preset}: nothing is left to do"
        );
        focused_on(&shell, &mut cx, side);
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn each_pane_goes_back_to_its_own_folder_after_a_swap(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 1);
    let before = [0, 1].map(|side| back(&shell, &mut cx, side));
    cx.simulate_keystrokes(KEY);
    lands(&shell, &mut cx, 0, "/right");
    lands(&shell, &mut cx, 1, "/left");
    for (side, from) in [(0, "/left"), (1, "/right")] {
        let mut want = before[side].clone();
        want.push(at_top(from));
        assert_eq!(back(&shell, &mut cx, side), want, "one Back step");
    }
    focused_on(&shell, &mut cx, 1);
    step(&shell, &mut cx, 0, Step::Back);
    assert_eq!(
        asked(&shell, &mut cx),
        ["/left", "/left"],
        "Back moves one pane"
    );
    step(&shell, &mut cx, 1, Step::Back);
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"]);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_repeat_waits_for_both_panes_and_then_swaps_back(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    cx.simulate_keystrokes(KEY);
    assert_eq!(listed(), ["/right"], "one swap is on its way");
    lands(&shell, &mut cx, 0, "/right");
    cx.simulate_keystrokes(KEY);
    assert_eq!(listed(), ["/left"], "the right pane is still on its way");
    assert_eq!(asked(&shell, &mut cx), ["/right", "/left"]);
    lands(&shell, &mut cx, 1, "/left");
    cx.simulate_keystrokes(KEY);
    lands(&shell, &mut cx, 0, "/left");
    lands(&shell, &mut cx, 1, "/right");
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"]);
    assert!(!swapping(&shell, &mut cx));
    focused_on(&shell, &mut cx, 0);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_repeat_keeps_the_recovery_of_the_swap_still_out(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    let before = [0, 1].map(|side| back(&shell, &mut cx, side));
    let session = saved(&shell, &mut cx);
    cx.simulate_keystrokes(KEY);
    lands(&shell, &mut cx, 0, "/right");
    cx.simulate_keystrokes(KEY);
    // "/left" is gone: the right pane cannot open it, and the left one cannot go back to it yet.
    refuses(&shell, &mut cx, 1);
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "both go back");
    cx.simulate_keystrokes(KEY);
    refuses(&shell, &mut cx, 0);
    lands(&shell, &mut cx, 1, "/right");
    assert_eq!([0, 1].map(|side| back(&shell, &mut cx, side)), before);
    assert_eq!(saved(&shell, &mut cx), session, "never one folder twice");
    step(&shell, &mut cx, 0, Step::Retry);
    lands(&shell, &mut cx, 0, "/left");
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "it came back");
    assert_eq!([0, 1].map(|side| back(&shell, &mut cx, side)), before);
    assert_eq!(saved(&shell, &mut cx), session);
    cx.simulate_keystrokes(KEY);
    lands(&shell, &mut cx, 0, "/right");
    lands(&shell, &mut cx, 1, "/left");
    assert!(saved(&shell, &mut cx).contains(r#""paths":["/right","/left"]"#));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn one_folder_in_both_panes_asks_for_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/same", "/same"], 0);
    cx.simulate_keystrokes(KEY);
    assert_eq!(asked(&shell, &mut cx), ["/same", "/same"]);
    assert_eq!(sent(), Vec::<String>::new(), "no pane listed again");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_single_pane_ignores_the_key(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    for view in [View::List, View::Columns, View::Grid] {
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
        cx.run_until_parked_with_frame();
        sent();
        cx.simulate_keystrokes(KEY);
        assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "{view:?}");
        assert_eq!(sent(), Vec::<String>::new(), "{view:?} listed again");
        shell.read_with(&cx, |shell, _| assert_eq!(shell.view, view));
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn an_outside_action_swaps_like_the_key(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    let reply = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.run_builtin_action("swapPanes", window, cx)
        })
    });
    assert_eq!(reply.code, keys::actions::RAN);
    lands(&shell, &mut cx, 0, "/right");
    assert_eq!(asked(&shell, &mut cx), ["/right", "/left"]);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_custom_shortcut_moves_the_action_to_another_chord(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    shell.update_in(&mut cx, |shell, window, cx| {
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.user_keys.facts.keys =
            keys::user::parse("[[ctrlshift]]\nkey = \"Y\"\naction = \"swapPanes\"\n");
        shell.user_keys_changed(window, cx);
    });
    cx.simulate_keystrokes("ctrl-shift-y");
    lands(&shell, &mut cx, 0, "/right");
    assert_eq!(asked(&shell, &mut cx), ["/right", "/left"]);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn the_chord_is_free_of_every_other_action() {
    // The raw tables, so a row another one shadows still counts as a collision.
    let rows: Vec<_> = keys::PRESET_KEYS
        .iter()
        .chain(keys::SHARED_KEYS)
        .filter(|row| row.key == "F3" && row.mods == "shift")
        .map(|row| (row.preset, row.action))
        .collect();
    assert_eq!(rows, [("all", "swapPanes")]);
    for preset in PRESETS {
        let bound = keys::binding_rows(preset, Frontend::Gui)
            .find(|row| row.action == "swapPanes")
            .map(|row| row.keys);
        assert_eq!(bound, Some(KEY), "{preset}");
    }
    assert!(keys::actions::builtin_ids().contains(&"swapPanes"));
}

#[gpui::test]
fn held_swap_does_not_swap_the_panes_back(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "default", ["/left", "/right"], 0);
    cx.simulate_keystrokes(KEY);
    assert_eq!(asked(&shell, &mut cx), ["/right", "/right"]);
    lands(&shell, &mut cx, 0, "/right");
    lands(&shell, &mut cx, 1, "/left");
    assert_eq!(asked(&shell, &mut cx), ["/right", "/left"]);
    let _ = listed();
    shell.update_in(&mut cx, |shell, window, cx| {
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse(KEY).unwrap(),
            is_held: true,
            prefer_character_input: false,
        };
        shell.key(&event, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(asked(&shell, &mut cx), ["/right", "/left"]);
    assert!(listed().is_empty());
}
