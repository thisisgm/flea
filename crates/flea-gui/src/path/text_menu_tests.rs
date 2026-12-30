//! The path field opens the rename field's text menu on a right press and keeps the keyboard and its line through it.
use crate::path::view::PathView;
use crate::window::rename::menu::text_menu_tests::{row_ids, row_point, ROWS};
use gpui::Platform as _;
use gpui::{
    div, point, prelude::*, px, size, AppContext, ClipboardItem, Context, Entity,
    EntityInputHandler, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchPhase, VisualTestContext, Window,
};

// The field mounted 280 by 26 at (80, 20) in a 700 by 360 window, room for the card below it.
struct Host(Entity<PathView>);

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .absolute()
                .left(px(80.))
                .top(px(20.))
                .w(px(280.))
                .h(px(26.))
                .child(self.0.clone()),
        )
    }
}

fn field(cx: &mut TestAppContext) -> (Entity<PathView>, VisualTestContext) {
    let (host, mut cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| {
            PathView::new(
                std::sync::Arc::new(crate::test_catalogs::english()),
                Box::new(crate::path::suggestions::Unranked),
                cx,
            )
        }))
    });
    cx.simulate_resize(size(px(700.), px(360.)));
    let view = host.read_with(&cx, |host, _| host.0.clone());
    view.update_in(&mut cx, |v, w, cx| v.open(w, cx));
    cx.run_until_parked_with_frame();
    view.update_in(&mut cx, |v, w, cx| {
        v.replace_text_in_range(None, "/tmp", w, cx);
    });
    draw(&mut cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, cx| {
        w.refresh();
        w.draw(cx);
    });
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>, button: MouseButton) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, button, Modifiers::none());
    cx.simulate_mouse_up(at, button, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
}

#[gpui::test]
fn pointer_moves_the_text_menu_cursor_with_either_hover_setting(cx: &mut TestAppContext) {
    let (view, mut cx) = field(cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/menu".into()),
    );
    click(&mut cx, point(px(200.), px(33.)), MouseButton::Right);
    let state = |view: &Entity<PathView>, cx: &mut VisualTestContext| {
        view.read_with(cx, |v, _| {
            v.text_menu
                .menu
                .borrow()
                .card
                .as_ref()
                .and_then(|card| card.cursor)
        })
    };
    let before = state(&view, &mut cx);
    let target = ROWS.iter().position(|id| *id == "edit:selectAll");
    assert_ne!(before, target, "the menu opens away from Select All");
    for (on, id) in [(false, "edit:selectAll"), (true, "edit:paste")] {
        cx.update(|_, cx| cx.set_global(crate::list::hover_wash::HoverWash(on)));
        let at = view.read_with(&cx, |v, _| row_point(&v.text_menu.menu.borrow(), id));
        cx.simulate_mouse_move(at, None, Modifiers::none());
        draw(&mut cx);
        assert_eq!(
            state(&view, &mut cx),
            ROWS.iter().position(|row| *row == id)
        );
    }
}

#[gpui::test]
fn a_right_press_in_the_path_field_opens_the_text_menu(cx: &mut TestAppContext) {
    let (view, mut cx) = field(cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/menu".into()),
    );
    let inside = point(px(200.), px(33.));
    click(&mut cx, inside, MouseButton::Right);
    let ids = view.read_with(&cx, |v, _| row_ids(&v.text_menu.menu.borrow()));
    assert_eq!(ids, ROWS);
    // Paste goes in at the caret, the card closes and the field still edits with the keyboard.
    let paste = view.read_with(&cx, |v, _| {
        row_point(&v.text_menu.menu.borrow(), "edit:paste")
    });
    click(&mut cx, paste, MouseButton::Left);
    view.read_with(&cx, |v, _| {
        assert!(!v.text_menu.opened());
        assert!(v.entry.editing, "the path field stays open");
        assert_eq!(v.entry.text, "/tmp/menu");
    });
    // The card holds the keyboard: Escape closes it and leaves the field open; the next key types.
    click(&mut cx, inside, MouseButton::Right);
    assert!(view.read_with(&cx, |v, _| v.text_menu.opened()));
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    view.read_with(&cx, |v, _| {
        assert!(!v.text_menu.opened());
        assert!(v.entry.editing, "Escape closes only the card");
    });
    cx.simulate_input("a");
    draw(&mut cx);
    assert_eq!(
        view.read_with(&cx, |v, _| v.entry.text.clone()),
        "/tmp/menua",
        "the field types once the card closes"
    );
    // Select All, then Cut empties the line onto the clipboard.
    click(&mut cx, inside, MouseButton::Right);
    let all = view.read_with(&cx, |v, _| {
        row_point(&v.text_menu.menu.borrow(), "edit:selectAll")
    });
    click(&mut cx, all, MouseButton::Left);
    click(&mut cx, inside, MouseButton::Right);
    let cut = view.read_with(&cx, |v, _| {
        row_point(&v.text_menu.menu.borrow(), "edit:cut")
    });
    click(&mut cx, cut, MouseButton::Left);
    assert_eq!(view.read_with(&cx, |v, _| v.entry.text.clone()), "");
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()),
        Some("/tmp/menua".into())
    );
}

fn cursor(view: &Entity<PathView>, cx: &mut VisualTestContext) -> Option<usize> {
    view.read_with(cx, |v, _| {
        v.text_menu
            .menu
            .borrow()
            .card
            .as_ref()
            .and_then(|card| card.cursor)
    })
}

#[gpui::test]
fn a_right_press_on_a_text_menu_row_closes_without_running_it(cx: &mut TestAppContext) {
    let (view, mut cx) = field(cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/menu".into()),
    );
    for button in [MouseButton::Right, MouseButton::Middle] {
        click(&mut cx, point(px(200.), px(33.)), MouseButton::Right);
        let paste = view.read_with(&cx, |v, _| {
            row_point(&v.text_menu.menu.borrow(), "edit:paste")
        });
        click(&mut cx, paste, button);
        view.read_with(&cx, |v, _| {
            assert!(
                !v.text_menu.opened(),
                "a non-left press closes the card: {button:?}"
            );
            assert!(v.entry.editing, "the path field stays open");
            assert_eq!(v.entry.text, "/tmp", "a non-left press never pastes");
        });
    }
}

#[gpui::test]
fn one_wheel_notch_down_steps_the_text_menu_one_row_down(cx: &mut TestAppContext) {
    let (view, mut cx) = field(cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/menu".into()),
    );
    click(&mut cx, point(px(200.), px(33.)), MouseButton::Right);
    cx.update(|_, cx| cx.set_global(crate::list::hover_wash::HoverWash(true)));
    let at = view.read_with(&cx, |v, _| {
        row_point(&v.text_menu.menu.borrow(), "edit:paste")
    });
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw(&mut cx);
    let index = |id: &str| ROWS.iter().position(|row| *row == id);
    assert_eq!(cursor(&view, &mut cx), index("edit:paste"));
    let notch = crate::input::PLATFORM_SCROLL_GAIN;
    for (lines, id) in [(-notch, "edit:selectAll"), (notch, "edit:paste")] {
        cx.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Lines(point(0., lines)),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        draw(&mut cx);
        assert_eq!(cursor(&view, &mut cx), index(id), "lines {lines}");
    }
}

#[gpui::test]
fn text_menu_paste_uses_the_same_first_line_as_keyboard_paste(cx: &mut TestAppContext) {
    use super::{apply, can_paste, Applied};
    use crate::path::entry::Entry;

    let (_, mut cx) = field(cx);
    cx.update(|_, cx| {
        let mut entry = Entry::default();
        entry.begin("old");
        entry.select_all();
        for text in ["", "\u{85}", "\nfoo"] {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                ClipboardItem::new_string(text.into()),
            );
            assert!(!can_paste(cx));
            assert_eq!(apply(&mut entry, "edit:paste", cx), Applied::Nothing);
            assert_eq!(entry.text, "old");
            assert_eq!(entry.selected, 0..3);
        }
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(" a\tb\u{85} c \r\nignored".into()),
        );
        assert!(can_paste(cx));
        assert_eq!(apply(&mut entry, "edit:paste", cx), Applied::Edited);
        assert_eq!(entry.text, " ab c ");
    });
}

#[gpui::test]
fn text_menu_actions_preserve_ime_preedit_started_while_open(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;

    let (view, mut cx) = field(cx);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/menu".into()),
    );
    click(&mut cx, point(px(200.), px(33.)), MouseButton::Right);
    assert!(view.read_with(&cx, |v, _| v.text_menu.opened()));
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.replace_and_mark_text_in_range(None, "draft", Some(1..3), window, cx);
        });
    });
    let paste = view.read_with(&cx, |v, _| {
        row_point(&v.text_menu.menu.borrow(), "edit:paste")
    });
    click(&mut cx, paste, MouseButton::Left);
    view.read_with(&cx, |v, _| {
        assert_eq!(v.entry.text, "/tmpdraft");
        assert_eq!(v.entry.marked, Some(4..9));
        assert_eq!(v.entry.selected, 5..7);
    });
    assert_eq!(
        cx.platform()
            .read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text()),
        Some("/menu".into())
    );
}
