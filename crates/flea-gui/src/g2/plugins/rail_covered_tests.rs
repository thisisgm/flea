//! Search and Trash cover the folder without listing one: opened or closed after a rail row was chosen, they are the newer choice.
use super::{
    rail_activation_tests::*, rail_handoff_tests::*, rail_navigated_tests::*,
    rail_outrank_tests::*, rail_place_fixture::*, rail_queued_tests::*,
};
use crate::{feedback::delay::SHOW_AFTER_MS, state::Shell};
use flea::{
    keys::sequence::Seat,
    ui_logic_rail_places::order::{tag_entries, trash_entry},
};
use gpui::{App, Entity, NavigationDirection, TestAppContext, VisualTestContext, Window};
use std::time::Duration;

pub(super) type Go = fn(&Entity<Shell>, &mut Window, &mut App);

/// What covers the left pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cover {
    Nothing,
    Search,
    Trash,
}
use Cover::*;

/// Runs a resolved action as a key and an outside `flea --action` do.
fn key_action(action: &'static str, shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    shell.update(cx, |s, cx| {
        s.run_key_action(action, Seat::default(), false, false, window, cx);
    });
}

/// Each way the user opens or closes a cover: its name, what covers the pane before and after, and the input.
pub(super) const WAYS: [(&str, Cover, Cover, Go); 9] = [
    ("toolbar search", Nothing, Search, |shell, window, cx| {
        shell.update(cx, |s, cx| s.chrome_action("search", window, cx));
    }),
    ("f", Nothing, Search, |_, window, cx| {
        press("escape", window, cx);
        press("f", window, cx);
    }),
    ("escape from search", Search, Nothing, |_, window, cx| {
        press("escape", window, cx);
        press("escape", window, cx);
    }),
    ("openTrash", Nothing, Trash, |shell, window, cx| {
        key_action("openTrash", shell, window, cx);
    }),
    // The first Escape hands the keyboard from the rail to what covers the pane.
    ("escape from trash", Trash, Nothing, |_, window, cx| {
        press("escape", window, cx);
        press("escape", window, cx);
    }),
    ("backspace in trash", Trash, Nothing, |_, window, cx| {
        press("escape", window, cx);
        press("backspace", window, cx);
    }),
    ("escape action", Trash, Nothing, |shell, window, cx| {
        press("escape", window, cx);
        key_action("escape", shell, window, cx);
    }),
    ("trash back button", Trash, Nothing, |shell, _, cx| {
        let pane = shell.read(cx).trash.as_ref().unwrap().pane.clone();
        pane.update(cx, |pane, cx| pane.back_pressed(cx));
    }),
    ("mouse back", Trash, Nothing, |_, window, cx| {
        side_button(NavigationDirection::Back, window, cx)
    }),
];

pub(super) fn cover(shell: &Shell, cx: &App) -> Cover {
    let search = &shell.panes[0].as_ref().unwrap().search.owner;
    match (search.typing(), shell.trash_opened(cx)) {
        (false, false) => Nothing,
        (true, false) => Search,
        (false, true) => Trash,
        (true, true) => panic!("search and Trash both cover the pane"),
    }
}

/// /files settled under `before`, with Trash mounted.
pub(super) fn covered(before: Cover, shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settled(false, shell, cx);
    trash(before == Trash, shell, cx);
    if before == Search {
        cx.update(|window, cx| {
            shell.update(cx, |s, cx| s.search_action("search", window, cx));
        });
    }
    // Trash is drawn, and takes keys, only once its opening has waited for its first rows.
    cx.advance_clock(Duration::from_millis(2 * SHOW_AFTER_MS));
    frame(cx);
    assert_eq!(shell.read_with(cx, cover), before);
}

#[gpui::test]
fn plugin_rail_queued_open_yields_to_search_or_trash_opened_or_closed_since(
    cx: &mut TestAppContext,
) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            for (way, before, after, go) in WAYS {
                // The Trash pane tells the window of its click in an effect, and no click comes between a draw and what it deferred.
                if drawn && way == "trash back button" {
                    continue;
                }
                let case = format!("remote_row={remote_row} drawn={drawn} {way}");
                let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
                covered(before, &shell, &mut cx);
                focus_row(&shell, ROW, &mut cx);
                enter_then_at(drawn, "/files", &shell, &mut cx, |shell, window, cx| {
                    go(shell, window, cx);
                    assert_eq!(cover(shell.read(cx), cx), after, "{case} ran");
                });
                frame(&mut cx);
                assert!(!mounts.mounting(), "{case} starts no mount");
                assert_eq!(shell.read_with(&cx, cover), after, "{case} stands");
                assert_eq!(place(&shell, 0, &mut cx), "/files", "{case}");
            }
        }
    }
}

/// The history service answers the newest read, as its background task does, while that task is still out.
pub(super) fn publish(shell: &Entity<Shell>, cx: &mut App) {
    let producer = shell.read(cx).rail.as_ref().unwrap().places.clone();
    let service = producer.read(cx).places.clone();
    service.update(cx, |service, cx| {
        service.history_reads += 1;
        cx.notify();
    });
}

#[gpui::test]
fn plugin_rail_recent_asked_before_search_or_trash_changed_never_opens(cx: &mut TestAppContext) {
    for arrived in [false, true] {
        for (way, before, after, go) in WAYS {
            // A key press draws the frame first, so a history that already came is open before the key acts.
            let keyed = way == "f" || way.starts_with("escape") || way.starts_with("backspace");
            if arrived && keyed {
                continue;
            }
            let case = format!("arrived={arrived} {way}");
            let (_fixture, shell, _mounts, mut cx) = remote(cx);
            covered(before, &shell, &mut cx);
            add_recent(&shell, &mut cx);
            focus_row(&shell, RECENT, &mut cx);
            cx.update(|window, cx| {
                press("enter", window, cx);
                if !arrived {
                    go(&shell, window, cx);
                    publish(&shell, cx);
                    return;
                }
                publish(&shell, cx);
                // Runs once the producer took the history and before the draw that would open it.
                let shell = shell.clone();
                window.defer(cx, move |window, cx| {
                    let places = &shell.read(cx).rail.as_ref().unwrap().places;
                    assert!(places.read(cx).recent_queued(), "the history waits");
                    go(&shell, window, cx);
                });
            });
            frame(&mut cx);
            frame(&mut cx);
            assert!(!in_recent(&shell, &mut cx), "{case}");
            assert_eq!(shell.read_with(&cx, cover), after, "{case} stands");
            assert_eq!(place(&shell, 0, &mut cx), "/files", "{case}");
        }
    }
}

/// The rail's own Trash and tag rows list no folder either, even with Trash already open.
#[gpui::test]
fn plugin_rail_recent_asked_before_a_trash_or_tag_row_never_opens(cx: &mut TestAppContext) {
    let tag = tag_entries(&[true; 7]).remove(0);
    for (before, row, after) in [
        (Nothing, trash_entry(), Trash),
        (Trash, trash_entry(), Trash),
        (Nothing, tag, Search),
    ] {
        let case = format!("{before:?} then {:?}", row.kind);
        let (_fixture, shell, _mounts, mut cx) = remote(cx);
        covered(before, &shell, &mut cx);
        add_recent(&shell, &mut cx);
        focus_row(&shell, RECENT, &mut cx);
        cx.update(|window, cx| {
            press("enter", window, cx);
            let places = shell.read(cx).rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| {
                let mut sections = places.sections.clone();
                sections[0].rows.insert(0, row);
                places.replace_sections(sections, cx);
                places.activate(0, cx);
            });
            // The history read runs only once the executor does, after this draw.
            window.refresh();
            window.draw(cx);
        });
        let searching = |s: &Shell| s.panes[0].as_ref().unwrap().search.owner.active();
        for drawn in ["the draw", "the history's own read"] {
            assert!(!in_recent(&shell, &mut cx), "{case}, after {drawn}");
            let shown = shell.read_with(&cx, |s, cx| (s.trash_opened(cx), searching(s)));
            assert_eq!(
                shown,
                (after == Trash, after == Search),
                "{case}, after {drawn}"
            );
            frame(&mut cx);
        }
    }
}
