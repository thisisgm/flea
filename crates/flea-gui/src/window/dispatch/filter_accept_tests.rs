//! Issue 475: Shift+Enter accepts the typed / or f line and hands the keys to the narrowed list, with no row opened.
use super::super::{
    search_open_tests::answer,
    test_shell::{asked_on, land_on, open_root_with, row, sent},
};
use crate::{backend::Backend, state::Shell};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::cell::RefCell;

#[path = "filter_pin_tests.rs"]
mod filter_pin_tests;

thread_local! {
    static OPENED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

// The test launcher: records what the opener hands the default app, never starting a process.
fn record(argv: &[String]) -> crate::g2::open_with_properties::lane::Exit {
    OPENED.with(|opened| opened.borrow_mut().push(argv[2..].join(" ")));
    (Some(0), String::new())
}

fn launched(cx: &mut VisualTestContext) -> Vec<String> {
    cx.run_until_parked();
    OPENED.with(|opened| std::mem::take(&mut *opened.borrow_mut()))
}

/// Every view the main window draws, and each side of Dual.
const PANES: [(&str, usize); 5] = [
    ("list", 0),
    ("columns", 0),
    ("grid", 0),
    ("dual", 0),
    ("dual", 1),
];

/// `view` with /files landed as notes.txt, nuts.txt and zeta.md, and the keys on `side`.
fn mounted<'a>(
    cx: &'a mut TestAppContext,
    view: &str,
    side: usize,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let (shell, cx) = open_root_with(cx, &format!(r#""keys":"default","view":"{view}""#), None);
    for pane in 0..if view == "dual" { 2 } else { 1 } {
        let rows = ["notes.txt", "nuts.txt", "zeta.md"].map(|name| row(name, false));
        land_on(&shell, cx, pane, "/files", rows.to_vec(), 3, 1);
    }
    shell.update(cx, |shell, _| {
        shell.focus_side = side;
        shell.opener[side].launch = record;
    });
    launched(cx);
    sent();
    (shell, cx)
}

fn type_n(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("/ n");
}

/// The backend's answer to the typed n: notes.txt and nuts.txt.
fn matched(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) {
    let id = shell.read_with(cx, |shell, _| {
        let owner = &shell.panes[side].as_ref().unwrap().filter.owner;
        owner.asked().expect("the typed key asked").id
    });
    let line = format!(
        r#"{{"t":"filtered","id":{id},"query":"n","n":3,"rows":[0,1],"ms":0.010,"listing":1}}"#
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(side, Backend::test_reply_line(&line), window, cx)
        });
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

/// The query, whether its line still types, the rows shown and the cursor.
fn filter(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
) -> (String, bool, Option<Vec<usize>>, usize) {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[side].as_ref().unwrap();
        let owner = &host.filter.owner;
        (
            owner.query().to_owned(),
            owner.typing(),
            owner.shown(host.pane.held.listing).map(<[usize]>::to_vec),
            host.pane.cursor,
        )
    })
}

fn accepted(cursor: usize) -> (String, bool, Option<Vec<usize>>, usize) {
    ("n".into(), false, Some(vec![0, 1]), cursor)
}

fn opened_nothing(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize, step: &str) {
    assert!(launched(cx).is_empty(), "{step}: no file opened");
    assert_eq!(asked_on(shell, cx, side), "/files", "{step}: no folder");
}

fn list_has_keys(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        shell.focus.is_focused(window) && shell.keyboard.context == flea::keys::Context::Listing
    })
}

#[gpui::test]
fn shift_enter_accepts_the_filter_and_the_list_takes_the_next_keys(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, cx) = mounted(cx, view, side);
        type_n(cx);
        matched(&shell, cx, side);
        assert!(filter(&shell, cx, side).1, "{step}: the line types");
        cx.simulate_keystrokes("shift-enter");
        assert_eq!(filter(&shell, cx, side), accepted(0), "{step}");
        assert!(list_has_keys(&shell, cx), "{step}");
        opened_nothing(&shell, cx, side, &step);
        // Grid draws both matches in one row, so its next match is to the right.
        cx.simulate_keystrokes(if view == "grid" { "right" } else { "j" });
        assert_eq!(filter(&shell, cx, side), accepted(1), "{step}");
        cx.simulate_keystrokes("v");
        assert!(
            shell.read_with(cx, |shell, _| {
                !shell.panes[side].as_ref().unwrap().selected.is_empty()
            }),
            "{step}: v marks the row"
        );
        assert!(shell.read_with(cx, |shell, _| shell.quick_look.is_none()));
        cx.simulate_keystrokes("space");
        assert!(
            shell.read_with(cx, |shell, _| shell.quick_look.is_some()),
            "{step}: Space opens Quick Look"
        );
        assert_eq!(filter(&shell, cx, side).0, "n", "{step}: no key typed");
        opened_nothing(&shell, cx, side, &step);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn enter_opens_and_slash_escape_clears_after_an_accepted_filter(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, cx) = mounted(cx, view, side);
        type_n(cx);
        matched(&shell, cx, side);
        cx.simulate_keystrokes("shift-enter enter");
        assert_eq!(launched(cx), ["/files/notes.txt"], "{step}");
        assert_eq!(filter(&shell, cx, side), accepted(0), "{step}");
        // Issue 452: Shift+Enter pinned the filter, so the list's Escape leaves it and the line's clears it.
        cx.simulate_keystrokes("escape");
        assert_eq!(filter(&shell, cx, side), accepted(0), "{step}");
        cx.simulate_keystrokes("/ escape");
        let (query, typing, shown, _) = filter(&shell, cx, side);
        assert_eq!((query.as_str(), typing, shown), ("", false, None), "{step}");
        opened_nothing(&shell, cx, side, &step);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn plain_enter_still_opens_in_one_press_and_escape_still_cancels(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, cx) = mounted(cx, view, side);
        type_n(cx);
        matched(&shell, cx, side);
        cx.simulate_keystrokes("escape");
        let (query, typing, shown, _) = filter(&shell, cx, side);
        assert_eq!((query.as_str(), typing, shown), ("", false, None), "{step}");
        opened_nothing(&shell, cx, side, &step);
        type_n(cx);
        matched(&shell, cx, side);
        cx.simulate_keystrokes("enter");
        assert_eq!(launched(cx), ["/files/notes.txt"], "{step}");
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn shift_enter_ahead_of_the_answer_opens_nothing_when_it_lands(cx: &mut TestAppContext) {
    let (shell, cx) = mounted(cx, "list", 0);
    type_n(cx);
    cx.simulate_keystrokes("shift-enter");
    assert!(!filter(&shell, cx, 0).1, "the line commits at once");
    matched(&shell, cx, 0);
    assert_eq!(filter(&shell, cx, 0), accepted(0));
    opened_nothing(&shell, cx, 0, "the late answer");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn shift_enter_on_the_search_line_keeps_the_results_and_opens_nothing(cx: &mut TestAppContext) {
    for answered_first in [true, false] {
        let (shell, cx) = mounted(cx, "list", 0);
        cx.simulate_keystrokes("f n");
        let generation = shell.read_with(cx, |shell, _| {
            let owner = &shell.panes[0].as_ref().unwrap().search.owner;
            owner.session.r#gen as usize
        });
        let results = || vec![row("notes.txt", false), row("nuts.txt", false)];
        if answered_first {
            answer(&shell, cx, generation, results());
        }
        cx.simulate_keystrokes("shift-enter");
        if !answered_first {
            answer(&shell, cx, generation, results());
        }
        shell.read_with(cx, |shell, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let owner = &host.search.owner;
            assert!(owner.active() && !owner.typing() && !owner.session.leaving);
            assert_eq!(host.search.enter_after, None);
        });
        assert!(list_has_keys(&shell, cx));
        assert!(launched(cx).is_empty(), "answered first: {answered_first}");
        cx.simulate_keystrokes("j enter");
        assert_eq!(launched(cx), ["/files/nuts.txt"]);
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}
