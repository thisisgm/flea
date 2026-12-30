//! Commander's pane arrows: Alt+Left and Alt+Right focus the pane drawn there, Ctrl+Left and Ctrl+Right open this folder in the other one.
use super::places::{found, recent};
use super::*;
use crate::window::user_keys::test_fixture::samples;
use flea::keys::user::{self, Verdict};
use gpui::{Capslock, Keystroke, Modifiers};

const NOTHING: Vec<String> = Vec::new();

// The shared sampler has no arrows, which every real layout sends.
fn arrows(held: Modifiers, caps: Capslock) -> Option<Vec<(Keystroke, Modifiers)>> {
    let mut all = samples(held, caps)?;
    all.extend(["left", "right"].map(|key| {
        let stroke = Keystroke {
            key: key.into(),
            modifiers: held,
            ..Default::default()
        };
        (stroke, held)
    }));
    Some(all)
}

fn user_file(shell: &Entity<Shell>, cx: &mut VisualTestContext, text: &str) {
    shell.update_in(cx, |shell, window, cx| {
        let layout = (cx.keyboard_layout().id(), shell.mirrored());
        shell
            .user_keys
            .layout
            .refresh(layout, 0..=keys::MODIFIER_MASK, arrows);
        shell.user_keys.sample_keys = Some(arrows);
        shell.user_keys.facts.keys = user::parse(text);
        shell.user_keys_changed(window, cx);
    });
    cx.run_until_parked();
}

fn verdicts(shell: &Entity<Shell>, cx: &mut VisualTestContext, preset: &str) -> Vec<Verdict> {
    shell.read_with(cx, |shell, _| {
        let facts = &shell.user_keys.facts;
        facts.current_verdicts(preset).unwrap().to_vec()
    })
}

fn stop(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> &'static str {
    cx.update(|window, cx| shell.read(cx).focus_view(window, cx))
}

fn side(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| shell.focus_side)
}

fn view(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
    cx.run_until_parked_with_frame();
}

fn quit(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

// Tab walks the real ring until `area` has the keyboard.
fn walk(shell: &Entity<Shell>, cx: &mut VisualTestContext, area: &str) {
    for _ in 0..8 {
        if stop(shell, cx) == area {
            return;
        }
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    }
    panic!("Tab never reached {area}");
}

#[gpui::test]
fn alt_arrows_focus_the_drawn_pane_and_a_repeat_changes_nothing(cx: &mut TestAppContext) {
    for start in [0, 1] {
        let (shell, mut cx) = dual(cx, "commander", ["/left", "/right"], start);
        let before = stacks(&shell, &mut cx);
        for (key, want) in [
            ("alt-left", 0),
            ("alt-left", 0),
            ("alt-right", 1),
            ("alt-right", 1),
            ("alt-left", 0),
        ] {
            cx.simulate_keystrokes(key);
            focused_on(&shell, &mut cx, want);
            assert_eq!(sent(), NOTHING, "{key} from {start} asks for nothing");
        }
        assert_eq!(asked(&shell, &mut cx), ["/left", "/right"]);
        assert!(stacks(&shell, &mut cx) == before, "no Back step");
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn alt_arrows_leave_the_sidebar_the_path_bar_and_the_tab_strip(cx: &mut TestAppContext) {
    for area in ["rail", "chrome", "strip"] {
        let (shell, mut cx) = dual(cx, "commander", ["/files", "/right"], 0);
        cx.simulate_keystrokes("t");
        cx.run_until_parked();
        let next = shell.read_with(&cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().pane.greatest_listing + 1
        });
        land_on(&shell, &mut cx, 0, "/files", home(), 4, next);
        let folders = asked(&shell, &mut cx);
        sent();
        for (key, want) in [
            ("alt-right", 1),
            ("alt-right", 1),
            ("alt-left", 0),
            ("alt-left", 0),
        ] {
            walk(&shell, &mut cx, area);
            cx.simulate_keystrokes(key);
            focused_on(&shell, &mut cx, want);
        }
        assert_eq!(asked(&shell, &mut cx), folders, "{area}");
        assert_eq!(listed(), NOTHING, "{area}: no folder is opened");
        // The keyboard is really the list's: a cursor key moves that pane's cursor.
        cx.simulate_keystrokes("j");
        let cursor = shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor);
        assert_eq!(cursor, 1, "{area}");
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn ctrl_arrows_open_this_folder_in_the_other_pane(cx: &mut TestAppContext) {
    for key in ["ctrl-left", "ctrl-right"] {
        for from in [0, 1] {
            let folders = ["/left", "/right"];
            let (here, there) = (folders[from], folders[1 - from]);
            let (shell, mut cx) = dual(cx, "commander", folders, from);
            cx.simulate_keystrokes(key);
            assert_eq!(listed(), [here], "{key}: only the other pane asks");
            assert_eq!(asked(&shell, &mut cx), [here, here]);
            focused_on(&shell, &mut cx, from);
            lands(&shell, &mut cx, 1 - from, here);
            focused_on(&shell, &mut cx, from);
            sent();
            cx.simulate_keystrokes(key);
            assert_eq!(listed(), NOTHING, "{key}: it already shows this folder");
            step(&shell, &mut cx, 1 - from, Step::Back);
            assert_eq!(asked_on(&shell, &mut cx, 1 - from), there, "one Back step");
            assert_eq!(asked_on(&shell, &mut cx, from), here);
            quit(&shell, &mut cx);
        }
    }
}

#[gpui::test]
fn a_held_ctrl_arrow_opens_once(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "commander", ["/left", "/right"], 0);
    shell.update_in(&mut cx, |shell, window, cx| {
        let event = gpui::KeyDownEvent {
            keystroke: Keystroke::parse("ctrl-right").unwrap(),
            is_held: true,
            prefer_character_input: false,
        };
        shell.key(&event, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(asked(&shell, &mut cx), ["/left", "/right"]);
    quit(&shell, &mut cx);
}

#[gpui::test]
fn a_silent_or_refused_folder_leaves_both_keys_working(cx: &mut TestAppContext) {
    let (shell, mut cx) = dual(cx, "commander", ["/left", "/right"], 0);
    step(&shell, &mut cx, 1, Step::Open("/slow".into()));
    sent();
    cx.simulate_keystrokes("alt-right");
    focused_on(&shell, &mut cx, 1);
    cx.simulate_keystrokes("alt-left");
    focused_on(&shell, &mut cx, 0);
    // The other pane still waits for /slow, and the newer request takes over.
    cx.simulate_keystrokes("ctrl-right");
    assert_eq!(listed(), ["/left"]);
    assert_eq!(asked(&shell, &mut cx), ["/left", "/left"]);
    refuses(&shell, &mut cx, 1);
    sent();
    cx.simulate_keystrokes("ctrl-right");
    assert_eq!(listed(), ["/left"], "a refused folder is asked for again");
    focused_on(&shell, &mut cx, 0);
    quit(&shell, &mut cx);
}

#[gpui::test]
fn recent_and_a_search_open_the_folder_below_them(cx: &mut TestAppContext) {
    let root = std::env::var("HOME").expect("HOME");
    for from in [0, 1] {
        for results in [false, true] {
            let mut folders = ["/other"; 2];
            folders[from] = "/own";
            let (shell, mut cx) = dual(cx, "commander", folders, from);
            if results {
                shell.update_in(&mut cx, |shell, window, cx| {
                    shell.search_tag(from, "work", window, cx)
                });
                found(&shell, &mut cx, from, &root);
            } else {
                recent(&shell, &mut cx, from);
                lands(&shell, &mut cx, from, "/");
            }
            sent();
            cx.simulate_keystrokes("ctrl-right");
            assert_eq!(listed(), ["/own"], "side {from}, search {results}");
            assert_eq!(asked_on(&shell, &mut cx, 1 - from), "/own");
            shell.read_with(&cx, |shell, _| {
                let host = shell.panes[from].as_ref().unwrap();
                assert!(host.recent.on || host.search.owner.active(), "it stays");
            });
            // The other way round, the place over there closes for this folder.
            lands(&shell, &mut cx, 1 - from, "/own");
            let key = ["alt-right", "alt-left"][from];
            cx.simulate_keystrokes(key);
            focused_on(&shell, &mut cx, 1 - from);
            sent();
            cx.simulate_keystrokes("ctrl-left");
            assert_eq!(listed(), ["/own"], "side {from}, search {results}");
            lands(&shell, &mut cx, from, "/own");
            shell.read_with(&cx, |shell, _| {
                assert!(!shell.panes[from].as_ref().unwrap().recent.on);
            });
            quit(&shell, &mut cx);
        }
    }
}

// What each view asks its backend for on the four chords, and where the keyboard is afterwards.
fn single(cx: &mut TestAppContext, preset: &str, shown: View) -> [Vec<String>; 4] {
    let (shell, mut cx) = dual(cx, preset, ["/left", "/right"], 0);
    view(&shell, &mut cx, shown);
    step(&shell, &mut cx, 0, Step::Open("/files".into()));
    let next = shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    land_on(&shell, &mut cx, 0, "/files", home(), 4, next);
    cx.run_until_parked();
    sent();
    let asked = ["ctrl-right", "ctrl-left", "alt-right", "alt-left"].map(|key| {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert_eq!(shell.read_with(&cx, |shell, _| shell.view), shown);
        assert_eq!(side(&shell, &mut cx), 0, "{preset} {key}");
        sent()
    });
    assert_eq!(asked_on(&shell, &mut cx, 0), "/files", "{preset} {shown:?}");
    quit(&shell, &mut cx);
    asked
}

#[gpui::test]
fn outside_dual_the_ctrl_arrows_open_and_close_in_place(cx: &mut TestAppContext) {
    for shown in [View::List, View::Columns, View::Grid] {
        let before = single(cx, "default", shown);
        let now = single(cx, "commander", shown);
        assert_eq!(now, before, "{shown:?}");
        assert_eq!(now[2..], [NOTHING, NOTHING], "{shown:?}: Alt is quiet");
        if shown == View::List {
            assert!(now[0].iter().any(|line| line.contains(r#""outline""#)));
        }
    }
}

#[gpui::test]
fn no_other_preset_takes_the_pane_arrows(cx: &mut TestAppContext) {
    for preset in PRESETS.into_iter().filter(|name| *name != "commander") {
        let (shell, mut cx) = dual(cx, preset, ["/left", "/right"], 0);
        for key in ["ctrl-right", "ctrl-left"] {
            cx.simulate_keystrokes(key);
            assert_eq!(sent(), NOTHING, "{preset}: {key} opens in place in List");
            assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "{preset}");
        }
        cx.simulate_keystrokes("alt-right");
        focused_on(&shell, &mut cx, 0);
        assert_eq!(asked_on(&shell, &mut cx, 1), "/right", "{preset}");
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn every_preset_can_bind_the_three_actions(cx: &mut TestAppContext) {
    for preset in PRESETS {
        let (shell, mut cx) = dual(cx, preset, ["/left", "/right"], 0);
        user_file(
            &shell,
            &mut cx,
            "[[code]]\nkey = \"F13\"\naction = \"focusLeftPane\"\n\
             [[code]]\nkey = \"F14\"\naction = \"focusRightPane\"\n\
             [[code]]\nkey = \"F15\"\naction = \"openInOtherPane\"\n",
        );
        assert_eq!(verdicts(&shell, &mut cx, preset), vec![Verdict::Live; 3]);
        for area in ["list", "rail", "chrome"] {
            for (key, want) in [("f14", 1), ("f13", 0)] {
                walk(&shell, &mut cx, area);
                cx.simulate_keystrokes(key);
                focused_on(&shell, &mut cx, want);
            }
        }
        sent();
        cx.simulate_keystrokes("f15");
        assert_eq!(listed(), ["/left"], "{preset}");
        assert_eq!(asked(&shell, &mut cx), ["/left", "/left"], "{preset}");
        // Outside Dual a chord of the user's own opens nothing in place.
        view(&shell, &mut cx, View::List);
        sent();
        cx.simulate_keystrokes("f13 f14 f15");
        assert_eq!(sent(), NOTHING, "{preset}");
        quit(&shell, &mut cx);
    }
}

#[gpui::test]
fn a_users_own_binding_of_the_same_chord_wins(cx: &mut TestAppContext) {
    // Sample entry: [[alt]], key = "Left", action = "duplicate"; Ctrl+Right names what it replaced before.
    let text = "[[alt]]\nkey = \"Left\"\naction = \"duplicate\"\n\
                [[alt]]\nkey = \"Right\"\naction = \"newFolder\"\n\
                [[ctrl]]\nkey = \"Right\"\naction = \"duplicate\"\nreplaces = \"openInPlace\"\n\
                [[ctrl]]\nkey = \"Left\"\naction = \"none\"\nreplaces = \"closeInPlace\"\n";
    let (shell, mut cx) = dual(cx, "commander", ["/left", "/right"], 1);
    user_file(&shell, &mut cx, text);
    assert_eq!(
        verdicts(&shell, &mut cx, "commander"),
        [
            Verdict::Replaces("focusLeftPane"),
            Verdict::Replaces("focusRightPane"),
            Verdict::Replaces("openInOtherPane"),
            Verdict::Removed("openInOtherPane"),
        ]
    );
    sent();
    for (key, command) in [
        ("alt-left", Some("duplicate")),
        ("alt-right", Some("mkdir")),
        ("ctrl-right", Some("duplicate")),
        ("ctrl-left", None),
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        let ran: Vec<_> = sent()
            .iter()
            .filter_map(|line| flea::json::field_str(line, "c"))
            .filter(|name| name != "list")
            .collect();
        match command {
            Some(command) => assert!(ran.iter().any(|name| name == command), "{key}: {ran:?}"),
            None => assert_eq!(ran, NOTHING, "{key} was taken away"),
        }
        assert_eq!(side(&shell, &mut cx), 1, "{key} leaves the focus alone");
        assert_eq!(asked(&shell, &mut cx), ["/left", "/right"], "{key}");
    }
    quit(&shell, &mut cx);
}

#[gpui::test]
fn right_to_left_names_the_pane_by_where_it_is_drawn(cx: &mut TestAppContext) {
    use super::super::super::{rtl_mirror_tests::arabic, test_shell::open_root_with};
    let (shell, mut cx) = open_root_with(cx, r#""keys":"commander","view":"dual""#, None);
    settled(&shell, &mut cx, ["/first", "/second"], 0);
    arabic(&shell, &mut cx);
    // The first pane is the one on the right now.
    user_file(
        &shell,
        &mut cx,
        "[[code]]\nkey = \"F13\"\naction = \"focusLeftPane\"\n\
         [[code]]\nkey = \"F14\"\naction = \"focusRightPane\"\n",
    );
    for area in ["list", "rail", "chrome"] {
        for (key, want) in [
            ("alt-left", 1),
            ("alt-left", 1),
            ("alt-right", 0),
            ("f13", 1),
            ("f14", 0),
        ] {
            walk(&shell, &mut cx, area);
            cx.simulate_keystrokes(key);
            focused_on(&shell, &mut cx, want);
        }
    }
    sent();
    cx.simulate_keystrokes("ctrl-left");
    assert_eq!(listed(), ["/first"]);
    assert_eq!(asked(&shell, &mut cx), ["/first", "/first"]);
    focused_on(&shell, &mut cx, 0);
    // A user's Alt+Left is taken from the action that chord runs here.
    let own = "[[alt]]\nkey = \"Left\"\naction = \"duplicate\"\n";
    user_file(&shell, &mut cx, own);
    let want = [Verdict::Replaces("focusLeftPane")];
    assert_eq!(verdicts(&shell, &mut cx, "commander"), want);
    quit(&shell, &mut cx);
}

#[path = "pane_key_repeat_tests.rs"]
mod repeat;
