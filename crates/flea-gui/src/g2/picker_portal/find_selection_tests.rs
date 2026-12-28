use super::{answer, fixture, listed, press, Fixture, KeyDownEvent, Keystroke, Modifiers};
use gpui::{point, px, EntityInputHandler, TestAppContext};

fn start_find(f: &mut Fixture, rows: &str) {
    listed(f, &["alpha.txt", "notes.txt", "alpha.md", "z.txt"]);
    press(f, "/", Some("/"));
    press(f, "a", Some("a"));
    answer(f, 1, "a", rows);
    assert!(f.read(|picker| picker.find.owner.typing()));
}

fn open_refuses_hidden_file(cx: &mut TestAppContext, grid: bool) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let view = if grid { "grid" } else { "list" };
    f.update(|picker, cx| picker.set_view(view, cx));
    start_find(&mut f, "");
    f.update(|picker, cx| assert_eq!(picker.browse.listing.read(cx).view_mode(), view));
    press(&mut f, "enter", None);
    let button = f.cx.debug_bounds("picker-answer").unwrap();
    f.cx.simulate_click(button.center(), Modifiers::none());
    press(&mut f, "enter", None);
    f.update(|picker, cx| picker.accept(cx));
    assert!(f.checks.sent().is_empty());
    assert!(f.written().is_none());
    assert!(f.read(|picker| {
        picker.listing.total == 4 && picker.listing.shown_total == 0 && !picker.can_accept()
    }));

    press(&mut f, "escape", None);
    assert!(f.read(|picker| picker.can_accept()));
    f.update(|picker, cx| picker.accept(cx));
    assert!(f
        .checks
        .sent()
        .iter()
        .any(|line| { line.contains(r#""op":"mark""#) && line.contains("/d/alpha.txt") }));
}

#[gpui::test]
fn portal_list_open_refuses_hidden_cursor_file(cx: &mut TestAppContext) {
    open_refuses_hidden_file(cx, false);
}

#[gpui::test]
fn portal_grid_open_refuses_hidden_cursor_file(cx: &mut TestAppContext) {
    open_refuses_hidden_file(cx, true);
}

fn assert_range(f: &mut Fixture, cursor: usize) {
    assert_eq!(f.read(|picker| picker.listing.cursor), cursor);
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"paths","rows":[0,2],"listing":1}"#));
}

#[gpui::test]
fn portal_list_shift_down_uses_the_next_visible_row(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    start_find(&mut f, "0,2");
    // The first Shift+Down can also hand the keyboard from Find to the listing.
    f.cx.simulate_keystrokes("shift-down");
    f.cx.run_until_parked();
    assert_range(&mut f, 2);
}

#[gpui::test]
fn portal_list_shift_up_uses_the_previous_visible_row(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    start_find(&mut f, "0,2");
    press(&mut f, "down", None);
    assert_eq!(f.read(|picker| picker.listing.cursor), 2);
    f.cx.simulate_keystrokes("shift-up");
    f.cx.run_until_parked();
    assert_range(&mut f, 0);
}

#[gpui::test]
fn portal_list_shift_click_resolves_only_drawn_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    start_find(&mut f, "0,2");
    let listing = f.read(|picker| picker.browse.listing.clone());
    let position = f.cx.update(|_, cx| {
        let state = listing.read(cx).name_tip_state().borrow();
        let drawn = &state.drawn;
        drawn.mask.origin + point(px(80.), px(1.5 * drawn.metrics.row - drawn.scroll_y))
    });
    f.cx.simulate_click(
        position,
        Modifiers {
            shift: true,
            ..Default::default()
        },
    );
    f.cx.run_until_parked();
    assert_range(&mut f, 2);
}

#[gpui::test]
fn ctrl_l_from_picker_find_keeps_the_filter_and_focuses_location(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    start_find(&mut f, "0,2");
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    f.cx.simulate_keystrokes("ctrl-l");
    f.cx.run_until_parked();
    f.cx.update(|window, cx| assert!(path.read(cx).holds_keyboard(window)));
    assert!(f.read(|picker| {
        !picker.find.owner.typing()
            && picker.find.owner.query() == "a"
            && picker.listing.shown_total == 2
    }));
}

#[gpui::test]
fn ctrl_l_during_picker_find_composition_keeps_find_focused(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    start_find(&mut f, "0,2");
    let path = f.update(|picker, cx| picker.browse.path_view(cx));
    let picker = f.picker.clone();
    let marked = f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.replace_and_mark_text_in_range(None, "\u{7b46}", None, window, cx);
            picker
                .marked_text_range(window, cx)
                .expect("active preedit")
        })
    });

    f.cx.simulate_keystrokes("ctrl-l");
    f.cx.run_until_parked();
    f.cx.update(|window, cx| {
        assert!(!path.read(cx).holds_keyboard(window));
        assert_eq!(
            picker.update(cx, |picker, cx| picker.marked_text_range(window, cx)),
            Some(marked)
        );
    });
    assert!(f.read(|picker| picker.find.owner.typing() && picker.find.owner.query() == "a"));
}

#[gpui::test]
fn picker_find_honors_mac_select_all_binding(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    f.update(|picker, _| picker.chrome.preset = "mac".into());
    start_find(&mut f, "0,2");
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.key(
                &KeyDownEvent {
                    keystroke: Keystroke {
                        key: "a".into(),
                        modifiers: Modifiers {
                            platform: true,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
        });
    });
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.find.owner.typing()));
    assert!(!f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"paths""#)));
}

// Issue 475: Shift+Enter accepts the picker's filter as the main window does, answered or not, and chooses no file.
#[gpui::test]
fn portal_shift_enter_accepts_the_filter_and_chooses_nothing(cx: &mut TestAppContext) {
    for answered_first in [true, false] {
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        listed(&mut f, &["alpha.txt", "notes.txt", "alpha.md", "z.txt"]);
        press(&mut f, "/", Some("/"));
        press(&mut f, "a", Some("a"));
        if answered_first {
            answer(&mut f, 1, "a", "0,2");
        }
        f.cx.simulate_keystrokes("shift-enter");
        if !answered_first {
            answer(&mut f, 1, "a", "0,2");
        }
        f.cx.run_until_parked();
        assert!(f.checks.sent().is_empty() && f.written().is_none());
        assert!(f.read(|picker| {
            let owner = &picker.find.owner;
            owner.query() == "a" && !owner.typing() && picker.listing.shown_total == 2
        }));
        press(&mut f, "down", None);
        assert_eq!(f.read(|picker| picker.listing.cursor), 2);
        press(&mut f, "enter", None);
        assert!(f
            .checks
            .sent()
            .iter()
            .any(|line| line.contains("/d/alpha.md")));
    }
}

// Issue 452: the chooser pins nothing, so after Shift+Enter its Escape clears the filter before it can cancel the dialog.
#[gpui::test]
fn portal_shift_enter_leaves_escape_to_clear_the_filter(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt", "alpha.md", "z.txt"]);
    press(&mut f, "/", Some("/"));
    press(&mut f, "a", Some("a"));
    answer(&mut f, 1, "a", "0,2");
    f.cx.simulate_keystrokes("shift-enter");
    assert!(f.read(|picker| {
        let owner = &picker.find.owner;
        !owner.pinned() && picker.find.strip.borrow().text.pin.is_none()
    }));
    press(&mut f, "escape", None);
    assert!(f.read(|picker| !picker.find.owner.up()));
    assert!(f.written().is_none(), "the dialog stays open");
}
