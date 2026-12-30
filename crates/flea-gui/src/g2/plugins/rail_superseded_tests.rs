//! What replaces a rail row's open without a new listing: Trash closing, a search that changes in place, and a folder shortcut asked for before it.
use super::{
    rail_activation_tests::*,
    rail_covered_tests::{Cover::*, *},
    rail_handoff_tests::*,
    rail_navigated_tests::*,
    rail_outrank_tests::*,
    rail_place_fixture::frame,
    rail_queued_tests::*,
};
use crate::{
    g2::file_search::input::FindRoute,
    state::Shell,
    strips::query_input::Route,
    window::{dispatch::test_shell::land, user_keys::Bound},
};
use flea::{
    ui_logic_file_search::{Mode, Scope},
    ui_logic_rail_places::order::tag_entries,
};
use gpui::{
    point, px, App, Entity, KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    PlatformInput, TestAppContext, VisualTestContext, Window,
};
use std::time::{Duration, Instant};

/// A real folder, so a shortcut's check on it passes.
const DOCS: &str = env!("CARGO_MANIFEST_DIR");

/// The left pane's search: its mode, its query and its scope.
fn searched(shell: &Shell) -> (Mode, String, Scope) {
    let session = &shell.panes[0].as_ref().unwrap().search.owner.session;
    (session.mode, session.query.clone(), session.scope)
}

/// One press on the strip's scope words, against the frame already drawn.
fn press_scope(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    let position = {
        let s = shell.read(cx);
        let rect = s.geometry(window).panes[0];
        let strip = s.panes[0].as_ref().unwrap().search.strip.borrow();
        let boxes = &strip.prepared.as_ref().expect("the strip is drawn").boxes;
        assert!(boxes.scope_w > 2., "the scope words are drawn");
        point(px(rect.x + boxes.scope_x + 1.), px(rect.y + 4.))
    };
    let press = MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    };
    window.dispatch_event(PlatformInput::MouseDown(press), cx);
}

/// Each way an open strip changes and stays open: its name, the query and scope after it, and the input.
const EDITS: [(&str, &str, Scope, Go); 3] = [
    ("a typed key", "a", Scope::Folder, |_, window, cx| {
        press("escape", window, cx);
        press("a", window, cx);
    }),
    (
        "text the platform inserts",
        "a",
        Scope::Folder,
        |shell, window, cx| {
            shell.update(cx, |s, cx| {
                let entry = s.panes[0].as_ref().unwrap().search.owner.entry.clone();
                entry.borrow_mut().ime_replace(None, "a");
                let generation = entry.borrow().generation;
                FindRoute::commit(s, 0, generation, window, cx);
            })
        },
    ),
    ("the scope words", "", Scope::Home, press_scope),
];

#[gpui::test]
fn plugin_rail_queued_open_yields_to_a_search_changed_in_place(cx: &mut TestAppContext) {
    for remote_row in [false, true] {
        for drawn in [false, true] {
            for (way, query, scope, go) in EDITS {
                let case = format!("remote_row={remote_row} drawn={drawn} {way}");
                let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
                covered(Search, &shell, &mut cx);
                focus_row(&shell, ROW, &mut cx);
                let after = (Mode::Typing, query.to_owned(), scope);
                enter_then_at(drawn, "/files", &shell, &mut cx, |shell, window, cx| {
                    go(shell, window, cx);
                    assert_eq!(searched(shell.read(cx)), after, "{case} ran");
                });
                frame(&mut cx);
                assert!(!mounts.mounting(), "{case} starts no mount");
                let shown = shell.read_with(&cx, |s, _| searched(s));
                assert_eq!(shown, after, "{case} stands");
                assert_eq!(place(&shell, 0, &mut cx), "/files", "{case}");
            }
        }
    }
}

#[gpui::test]
fn plugin_rail_late_mount_yields_to_a_search_changed_in_place(cx: &mut TestAppContext) {
    for (way, query, scope, go) in EDITS {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        covered(Search, &shell, &mut cx);
        press_key(&shell, ROW, "enter", &mut cx);
        assert!(mounts.mounting(), "{way}");
        cx.update(|window, cx| go(&shell, window, cx));
        frame(&mut cx);
        finish(&mounts, &mut cx);
        let shown = shell.read_with(&cx, |s, _| searched(s));
        assert_eq!(shown, (Mode::Typing, query.to_owned(), scope), "{way}");
        assert_eq!(place(&shell, 0, &mut cx), "/files", "{way}");
    }
}

#[gpui::test]
fn plugin_rail_recent_asked_before_a_search_changed_in_place_never_opens(cx: &mut TestAppContext) {
    for (way, query, scope, go) in EDITS {
        let (_fixture, shell, _mounts, mut cx) = remote(cx);
        covered(Search, &shell, &mut cx);
        add_recent(&shell, &mut cx);
        focus_row(&shell, RECENT, &mut cx);
        cx.update(|window, cx| {
            press("enter", window, cx);
            go(&shell, window, cx);
            publish(&shell, cx);
        });
        frame(&mut cx);
        frame(&mut cx);
        assert!(!in_recent(&shell, &mut cx), "{way}");
        let shown = shell.read_with(&cx, |s, _| searched(s));
        assert_eq!(shown, (Mode::Typing, query.to_owned(), scope), "{way}");
    }
}

/// Leaving a search re-lists the folder; its landing must not invalidate a remote row clicked meanwhile.
#[gpui::test]
fn plugin_rail_remote_row_opens_after_a_search_exit_over_a_loading_folder(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    settled(false, &shell, &mut cx);
    cx.update(|window, cx| press("escape", window, cx));
    assert!(!on_rail(&shell, &mut cx), "the list starts focused");
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            assert!(s.search_action("search", window, cx));
            let typed = crate::g2::file_search::StripKey::Text("a".into());
            s.search_update(0, None, |search, host| search.key(typed, host), window, cx);
            let seq = s.panes[0].as_ref().unwrap().search.owner.session.r#gen;
            let searched = format!(
                r#"{{"t":"searched","n":1,"scanned":1,"ms":1,"cancelled":false,"gen":{seq},"walking":false}}"#
            );
            s.receive(0, crate::backend::Backend::test_reply_line(&searched), window, cx);
        });
    });
    frame(&mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            let escape = crate::g2::file_search::StripKey::Escape;
            s.search_update(0, None, |search, host| search.key(escape, host), window, cx);
            let host = s.panes[0].as_ref().unwrap();
            assert!(
                host.search.owner.session.leaving,
                "the exit leaves the session"
            );
            assert!(host.pane.busy(), "the exit lists the folder again");
        });
    });
    frame(&mut cx);
    click(&shell, ROW, &mut cx);
    assert!(mounts.mounting(), "the click asks for the mount");
    let listing = shell.read_with(&cx, |s, _| {
        s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
    });
    land(&shell, &mut cx, "/files", Vec::new(), listing);
    assert!(!shell.read_with(&cx, |s, _| {
        s.panes[0].as_ref().unwrap().search.owner.active()
    }));
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the remote folder opens");
    assert!(!on_rail(&shell, &mut cx), "the list keeps focus");
}

/// A tag row chosen over another tag keeps the search in the same mode.
#[gpui::test]
fn plugin_rail_queued_open_yields_to_a_newer_tag_over_an_older_one(cx: &mut TestAppContext) {
    let blue = tag_entries(&[true; 7])
        .into_iter()
        .find(|row| row.tag == Some("Blue"))
        .unwrap();
    for remote_row in [false, true] {
        let (_fixture, shell, mounts, mut cx) = focused(remote_row, cx);
        settled(false, &shell, &mut cx);
        let red = shell.update_in(&mut cx, |s, window, cx| {
            s.search_tag(0, "Red", window, cx);
            searched(s)
        });
        assert_eq!((red.0, red.1.as_str()), (Mode::Results, "tag:Red"));
        focus_row(&shell, ROW, &mut cx);
        cx.update(|window, cx| {
            press("enter", window, cx);
            let places = shell.read(cx).rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| {
                let mut sections = places.sections.clone();
                sections[0].rows.insert(0, blue.clone());
                places.replace_sections(sections, cx);
                places.activate(0, cx);
            });
        });
        frame(&mut cx);
        assert!(!mounts.mounting(), "remote_row={remote_row}");
        let shown = shell.read_with(&cx, |s, _| searched(s));
        assert_eq!(
            (shown.0, shown.1.as_str()),
            (Mode::Results, "tag:Blue"),
            "remote_row={remote_row}"
        );
    }
}

#[gpui::test]
fn plugin_rail_late_mount_yields_to_trash_closed_since(cx: &mut TestAppContext) {
    for (way, _, after, go) in WAYS.into_iter().filter(|way| way.1 == Trash) {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        covered(Trash, &shell, &mut cx);
        press_key(&shell, ROW, "enter", &mut cx);
        assert!(mounts.mounting(), "{way}");
        cx.update(|window, cx| go(&shell, window, cx));
        frame(&mut cx);
        assert_eq!(shell.read_with(&cx, cover), after, "{way} ran");
        finish(&mounts, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), "/files", "{way}");
    }
}

/// Trash left alone is still what the row was chosen from, so its mount opens and closes it.
#[gpui::test]
fn plugin_rail_late_mount_opens_over_the_trash_it_was_asked_from(cx: &mut TestAppContext) {
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    covered(Trash, &shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), REMOTE);
    assert_eq!(shell.read_with(&cx, cover), Nothing);
}

/// Runs a bound folder shortcut; nothing hears its check until the executor runs.
fn goto(shell: &Entity<Shell>, window: &mut Window, cx: &mut App) {
    let event = KeyDownEvent {
        keystroke: Keystroke::parse("ctrl-shift-y").unwrap(),
        is_held: false,
        prefer_character_input: false,
    };
    shell.update(cx, |s, cx| {
        Bound::Goto(DOCS.into()).dispatch(s, &event, window, cx);
        assert!(s.user_keys.goto.waiting(), "the folder is being checked");
    });
}

fn checked(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while shell.read_with(cx, |s, _| s.user_keys.goto.waiting()) {
        assert!(Instant::now() < deadline, "the folder check never answered");
        std::thread::sleep(Duration::from_millis(1));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn plugin_rail_row_outranks_a_folder_shortcut_still_being_checked(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    for row in [ROW, RECENT] {
        let (_fixture, shell, mounts, mut cx) = remote(cx);
        settled(false, &shell, &mut cx);
        add_recent(&shell, &mut cx);
        focus_row(&shell, row, &mut cx);
        cx.update(|window, cx| {
            goto(&shell, window, cx);
            press("enter", window, cx);
        });
        let ended = !shell.read_with(&cx, |s, _| s.user_keys.goto.waiting());
        checked(&shell, &mut cx);
        frame(&mut cx);
        cx.run_until_parked_with_frame();
        if row == ROW {
            finish(&mounts, &mut cx);
            assert_eq!(place(&shell, 0, &mut cx), REMOTE, "the newer row opens");
        } else {
            assert!(in_recent(&shell, &mut cx), "the newer Recent opens");
        }
        assert!(ended, "choosing {row} ends the check");
    }
}

/// With no row chosen since, the shortcut is the newest and still opens its folder.
#[gpui::test]
fn plugin_rail_older_mount_yields_to_a_folder_shortcut_asked_since(cx: &mut TestAppContext) {
    cx.scheduler().allow_parking();
    let (_fixture, shell, mounts, mut cx) = remote(cx);
    settled(false, &shell, &mut cx);
    press_key(&shell, ROW, "enter", &mut cx);
    cx.update(|window, cx| goto(&shell, window, cx));
    checked(&shell, &mut cx);
    finish(&mounts, &mut cx);
    assert_eq!(place(&shell, 0, &mut cx), DOCS);
}
