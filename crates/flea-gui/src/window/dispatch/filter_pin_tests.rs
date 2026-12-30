//! Issue 452: a pinned filter stands through the list's Escape, and only the strip's buttons, "/" or a new folder ends it.
use super::*;
use crate::window::u07_tests::read;
use gpui::{Bounds, Modifiers, Pixels};

#[path = "filter_clear_tests.rs"]
mod filter_clear_tests;
#[path = "filter_tip_tests.rs"]
mod filter_tip_tests;

/// The typed n answered on `side` of `view`, with the line still typing.
fn narrowed(
    cx: &mut TestAppContext,
    view: &str,
    side: usize,
) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = mounted(cx, view, side);
    type_n(&mut cx);
    matched(&shell, &mut cx, side);
    (shell, cx)
}

fn pinned(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> bool {
    shell.read_with(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().filter.owner.pinned()
    })
}

fn selected(shell: &Entity<Shell>, cx: &mut VisualTestContext, side: usize) -> Vec<usize> {
    shell.read_with(cx, |shell, _| {
        shell.panes[side].as_ref().unwrap().selected.clone()
    })
}

/// The query, whether its line types, and the rows shown: what a pin must hold still.
fn standing(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    side: usize,
) -> (String, bool, Option<Vec<usize>>) {
    let (query, typing, shown, _) = filter(shell, cx, side);
    (query, typing, shown)
}

fn held() -> (String, bool, Option<Vec<usize>>) {
    ("n".into(), false, Some(vec![0, 1]))
}

fn cleared() -> (String, bool, Option<Vec<usize>>) {
    (String::new(), false, None)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
}

fn pin_box(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds("filter-pin")
        .expect("the strip draws its pin")
}

fn click_pin(cx: &mut VisualTestContext) {
    let at = pin_box(cx).center();
    cx.simulate_click(at, Modifiers::none());
    draw(cx);
}

fn stop(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn escape_in_the_list_clears_the_marks_and_keeps_a_pinned_filter(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        assert!(
            !pinned(&shell, &mut cx, side),
            "{step}: a typed filter is open"
        );
        cx.simulate_keystrokes("shift-enter");
        assert!(pinned(&shell, &mut cx, side), "{step}: Shift+Enter pins");
        assert!(list_has_keys(&shell, &mut cx), "{step}");
        cx.simulate_keystrokes("ctrl-a");
        assert_eq!(selected(&shell, &mut cx, side), [0, 1], "{step}");
        assert!(
            pinned(&shell, &mut cx, side),
            "{step}: Ctrl+A keeps the pin"
        );
        cx.simulate_keystrokes("escape");
        assert!(
            selected(&shell, &mut cx, side).is_empty(),
            "{step}: marks go"
        );
        assert_eq!(standing(&shell, &mut cx, side), held(), "{step}");
        cx.simulate_keystrokes("escape escape");
        assert_eq!(
            standing(&shell, &mut cx, side),
            held(),
            "{step}: nor later ones"
        );
        assert!(pinned(&shell, &mut cx, side), "{step}");
        opened_nothing(&shell, &mut cx, side, &step);
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn escape_closes_quick_look_over_a_pinned_filter(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        cx.simulate_keystrokes("shift-enter space");
        assert!(
            shell.read_with(&cx, |shell, cx| shell.quick_look_open(cx)),
            "{step}"
        );
        cx.simulate_keystrokes("escape");
        assert!(
            shell.read_with(&cx, |shell, cx| !shell.quick_look_open(cx)),
            "{step}: Escape closes Quick Look"
        );
        assert_eq!(standing(&shell, &mut cx, side), held(), "{step}");
        assert!(pinned(&shell, &mut cx, side), "{step}");
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn escape_closes_the_row_menu_over_a_pinned_filter(cx: &mut TestAppContext) {
    let (shell, mut cx) = narrowed(cx, "list", 0);
    cx.simulate_keystrokes("shift-enter m");
    crate::window::dispatch::menus_tests::answer(&shell, &mut cx, &[0o100644]);
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.menu_opened()));
    cx.simulate_keystrokes("escape");
    assert!(shell.read_with(&cx, |shell, _| !shell.menu_opened()));
    assert_eq!(standing(&shell, &mut cx, 0), held());
    assert!(pinned(&shell, &mut cx, 0));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn escape_withdraws_a_notice_over_a_pinned_filter(cx: &mut TestAppContext) {
    let (shell, mut cx) = narrowed(cx, "list", 0);
    cx.simulate_keystrokes("shift-enter");
    shell.update(&mut cx, |shell, cx| shell.status_note("Copied 1 item", cx));
    assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), "Copied 1 item");
    cx.simulate_keystrokes("escape");
    assert_eq!(read(&shell, &mut cx, "lastMessage", &[]), "");
    assert_eq!(standing(&shell, &mut cx, 0), held());
    stop(&shell, &mut cx);
}

#[gpui::test]
fn escape_up_stays_in_the_folder_while_a_filter_is_pinned(cx: &mut TestAppContext) {
    let settings = r#""keys":"default","view":"list","escapeUp":true"#;
    let (shell, mut cx) = open_root_with(cx, settings, None);
    let rows = ["notes.txt", "nuts.txt", "zeta.md"].map(|name| row(name, false));
    land_on(&shell, &mut cx, 0, "/files", rows.to_vec(), 3, 1);
    type_n(&mut cx);
    matched(&shell, &mut cx, 0);
    cx.simulate_keystrokes("shift-enter escape");
    assert_eq!(
        asked_on(&shell, &mut cx, 0),
        "/files",
        "no climb out of the pin"
    );
    assert_eq!(standing(&shell, &mut cx, 0), held());
    // Unpinned, Escape clears the filter and the next one climbs, as before.
    click_pin(&mut cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(standing(&shell, &mut cx, 0), cleared());
    assert_eq!(asked_on(&shell, &mut cx, 0), "/files");
    cx.simulate_keystrokes("escape");
    assert_eq!(asked_on(&shell, &mut cx, 0), "/");
    stop(&shell, &mut cx);
}

#[gpui::test]
fn shift_enter_on_an_empty_line_pins_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = mounted(cx, "list", 0);
    cx.simulate_keystrokes("/");
    let empty = pin_box(&mut cx);
    cx.simulate_click(empty.center(), Modifiers::none());
    assert!(!pinned(&shell, &mut cx, 0), "the empty line's pin is off");
    assert!(filter(&shell, &mut cx, 0).1, "and the line keeps its caret");
    cx.simulate_keystrokes("n");
    assert_eq!(pin_box(&mut cx), empty, "typing does not move the pin");
    cx.simulate_keystrokes("backspace shift-enter");
    assert!(!pinned(&shell, &mut cx, 0));
    assert_eq!(
        standing(&shell, &mut cx, 0),
        cleared(),
        "the empty line closes"
    );
    assert!(list_has_keys(&shell, &mut cx));
    stop(&shell, &mut cx);
}

#[gpui::test]
fn the_pin_button_pins_and_unpins_without_moving_the_list(cx: &mut TestAppContext) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        let height = shell.read_with(&cx, |shell, _| shell.slots.strip_height_for(side));
        let resting = pin_box(&mut cx);
        click_pin(&mut cx);
        assert!(
            pinned(&shell, &mut cx, side),
            "{step}: the first press pins"
        );
        assert_eq!(standing(&shell, &mut cx, side), held(), "{step}");
        assert!(
            list_has_keys(&shell, &mut cx),
            "{step}: the list takes the keys"
        );
        assert_eq!(pin_box(&mut cx), resting, "{step}: the pin stays put");
        assert_eq!(
            shell.read_with(&cx, |shell, _| shell.slots.strip_height_for(side)),
            height,
            "{step}: no height jump"
        );
        click_pin(&mut cx);
        assert!(!pinned(&shell, &mut cx, side), "{step}: the second unpins");
        assert_eq!(
            standing(&shell, &mut cx, side),
            held(),
            "{step}: still filtered"
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(standing(&shell, &mut cx, side), cleared(), "{step}");
        opened_nothing(&shell, &mut cx, side, &step);
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn slash_reopens_a_pinned_line_where_escape_clears_and_shift_enter_pins_again(
    cx: &mut TestAppContext,
) {
    for (view, side) in PANES {
        let step = format!("{view} pane {side}");
        let (shell, mut cx) = narrowed(cx, view, side);
        cx.simulate_keystrokes("shift-enter /");
        assert_eq!(
            filter(&shell, &mut cx, side).0,
            "n",
            "{step}: the query stays"
        );
        assert!(filter(&shell, &mut cx, side).1, "{step}: the line types");
        assert!(!pinned(&shell, &mut cx, side), "{step}");
        cx.simulate_keystrokes("shift-enter");
        assert!(pinned(&shell, &mut cx, side), "{step}: pinned again");
        cx.simulate_keystrokes("/ escape");
        assert_eq!(standing(&shell, &mut cx, side), cleared(), "{step}");
        assert!(!pinned(&shell, &mut cx, side), "{step}");
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn another_folder_clears_a_pinned_filter_and_a_re_read_keeps_it(cx: &mut TestAppContext) {
    // Home commits the filter unpinned, whose strip leaves with the folder too.
    for (commit, pins) in [("home", false), ("shift-enter", true)] {
        let (shell, mut cx) = narrowed(cx, "list", 0);
        cx.simulate_keystrokes(commit);
        let rows = ["notes.txt", "nuts.txt", "zeta.md"].map(|name| row(name, false));
        land_on(&shell, &mut cx, 0, "/files", rows.to_vec(), 3, 2);
        assert_eq!(
            pinned(&shell, &mut cx, 0),
            pins,
            "{commit}: a re-read keeps it"
        );
        assert_eq!(filter(&shell, &mut cx, 0).0, "n", "{commit}");
        cx.simulate_keystrokes("backspace");
        assert_eq!(
            asked_on(&shell, &mut cx, 0),
            "/",
            "{commit}: Up still climbs"
        );
        land_on(&shell, &mut cx, 0, "/", vec![row("files", true)], 1, 3);
        assert_eq!(standing(&shell, &mut cx, 0), cleared(), "{commit}");
        assert!(!pinned(&shell, &mut cx, 0), "{commit}");
        assert!(
            shell.read_with(&cx, |shell, _| shell.slots.strips[0].is_none()),
            "{commit}: no strip over the new folder"
        );
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn each_dual_pane_pins_its_own_filter(cx: &mut TestAppContext) {
    for side in [0, 1] {
        let other = 1 - side;
        let (shell, mut cx) = narrowed(cx, "dual", side);
        // The button of the pane without the keyboard acts on that pane and brings the keys to it.
        let at = pin_box(&mut cx).center();
        shell.update(&mut cx, |shell, cx| shell.focus_pane(other, cx));
        cx.simulate_click(at, Modifiers::none());
        draw(&mut cx);
        assert!(pinned(&shell, &mut cx, side) && !pinned(&shell, &mut cx, other));
        assert_eq!(shell.read_with(&cx, |shell, _| shell.focus_side), side);
        assert_eq!(standing(&shell, &mut cx, other), cleared());
        // The other pane's own filter opens, stands and clears by Escape while this one stays pinned.
        shell.update(&mut cx, |shell, cx| shell.focus_pane(other, cx));
        type_n(&mut cx);
        matched(&shell, &mut cx, other);
        cx.simulate_keystrokes("enter escape");
        launched(&mut cx);
        assert_eq!(standing(&shell, &mut cx, other), cleared());
        assert_eq!(standing(&shell, &mut cx, side), held());
        assert!(pinned(&shell, &mut cx, side));
        stop(&shell, &mut cx);
    }
}

#[gpui::test]
fn the_strip_names_its_buttons_for_the_eye_and_for_a_screen_reader(cx: &mut TestAppContext) {
    let (shell, mut cx) = narrowed(cx, "list", 0);
    cx.simulate_accessibility_activation();
    for (label, way_out) in [("Pin filter", "esc clears"), ("Unpin filter", "pinned")] {
        draw(&mut cx);
        let tree = cx.update(|window, _| window.debug_a11y_tree_json().unwrap());
        for name in [label, "Clear filter"] {
            assert!(tree.contains(&format!("\"{name}\"")), "{name}: {tree}");
        }
        shell.read_with(&cx, |shell, _| {
            let strip = shell.panes[0].as_ref().unwrap().filter.strip.borrow();
            assert_eq!(strip.text.way_out.as_ref(), way_out);
            assert_eq!(strip.text.pin.as_ref().unwrap().label.as_ref(), label);
        });
        cx.simulate_keystrokes("shift-enter");
    }
    stop(&shell, &mut cx);
}
