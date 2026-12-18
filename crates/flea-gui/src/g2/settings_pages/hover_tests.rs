//! A pointer can lift a row without changing the destination of the next key.
use super::scroll_tests::{draw, lone, result_lines};
use super::tests::panel;
use super::{Ink, Request, SettingsView, Side};
use crate::list::hover_wash::HoverWash;
use flea::ui_logic_settings_pages::pages::SECTIONS;
use gpui::{px, size, Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc};

fn hover(cx: &mut VisualTestContext, row: Bounds<Pixels>, on: bool) {
    cx.update(|window, cx| {
        cx.set_global(HoverWash(on));
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let x = if on { 0.5 } else { 0.25 };
    cx.simulate_mouse_move(
        gpui::point(row.origin.x + row.size.width * x, row.center().y),
        None,
        Modifiers::none(),
    );
    draw(cx);
}

fn fills(cx: &mut VisualTestContext, row: Bounds<Pixels>) -> Vec<gpui::Hsla> {
    cx.update(|window, _| {
        let row = row.scale(window.scale_factor());
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds == row)
            .filter_map(|quad| quad.background.as_solid())
            .collect()
    })
}

#[gpui::test]
fn hover_preserves_the_rail_and_enter_only_moves_into_the_pane(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut view = SettingsView::new(panel("{}"), cx);
        view.panel.choose("view");
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(cx);
    let (cursor, focused, other, rail) = view.read_with(cx, |view, _| {
        let cursor = view.panel.cursor;
        let row = |i: usize| {
            let id = &view.panel.rows[i].id;
            view.probe.bounds(&format!("row:{id}")).unwrap()
        };
        (
            cursor,
            row(cursor),
            row(cursor + 1),
            view.probe.bounds("rail:view").unwrap(),
        )
    });
    let ink = cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()));
    for on in [false, true] {
        hover(cx, other, on);
        view.read_with(cx, |view, _| {
            assert_eq!((view.panel.cursor, view.panel.side), (cursor, Side::Rail));
        });
        assert_eq!(
            fills(cx, other).contains(&ink.foreground.opacity(crate::controls::ROW_HOVER)),
            on
        );
        assert_eq!(fills(cx, rail), [ink.selected]);
    }
    cx.simulate_keystrokes("enter");
    draw(cx);
    view.read_with(cx, |view, _| {
        assert_eq!((view.panel.cursor, view.panel.side), (cursor, Side::Pane));
        assert_eq!(view.panel.document().get("rememberViewPerFolder"), None);
    });
    assert!(fills(cx, focused).contains(&ink.foreground.opacity(crate::controls::ROW_FOCUS)));
    // GPUI returns to keyboard modality on Enter. Move the pointer to resume hover.
    hover(cx, other, true);
    assert!(fills(cx, other).contains(&ink.foreground.opacity(crate::controls::ROW_HOVER)));
    hover(cx, focused, true);
    assert_eq!(
        fills(cx, focused),
        [ink.foreground.opacity(crate::controls::ROW_FOCUS)]
    );
    cx.simulate_click(other.center(), Modifiers::none());
    view.read_with(cx, |view, _| {
        assert_eq!(view.panel.cursor, cursor + 1);
        assert_eq!(
            view.panel
                .document()
                .get("rememberViewPerFolder")
                .and_then(flea::jsondoc::Json::as_bool),
            Some(true)
        );
    });
}

#[gpui::test]
fn delete_uses_the_keyboard_favourite_even_after_hovering_another(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut panel = panel(
            r#"{"places":{"favourites":[{"label":"P","path":"/p"},{"label":"Q","path":"/q"}]}}"#,
        );
        panel.show_section("places");
        let view = SettingsView::new(panel, cx);
        window.focus(&view.focus, cx);
        view
    });
    let requests = Rc::new(RefCell::new(Vec::new()));
    let seen = requests.clone();
    cx.update(|_, cx| {
        cx.subscribe(&view, move |_, request: &Request, _| {
            seen.borrow_mut().push(request.clone())
        })
        .detach();
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(cx);
    let second = view.read_with(cx, |view, _| {
        let row = view
            .panel
            .rows
            .iter()
            .find(|row| row.favourite == Some(1))
            .unwrap();
        view.probe.bounds(&format!("row:{}", row.id)).unwrap()
    });
    hover(cx, second, true);
    cx.simulate_keystrokes("delete");
    assert!(requests.borrow().is_empty());
    cx.simulate_keystrokes("down");
    draw(cx);
    hover(cx, second, false);
    hover(cx, second, true);
    cx.simulate_keystrokes("delete");
    assert_eq!(*requests.borrow(), [Request::RemoveFavourite(0)]);
}

#[gpui::test]
fn hover_preserves_the_search_hit_opened_by_enter(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.simulate_keystrokes("/ s");
    draw(cx);
    let (section, index) = view.read_with(cx, |view, _| view.panel.hit_target().unwrap());
    let lines = result_lines(&view, cx);
    let id = (0..lines.len())
        .find(|&at| lone(&lines, at) && lines[at].1.is_some_and(|hit| hit > 0))
        .map(|at| &lines[at].0)
        .unwrap();
    let row = view.read_with(cx, |view, _| {
        view.probe.bounds(&format!("row:{id}")).unwrap()
    });
    let ink = cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()));
    for on in [false, true] {
        hover(cx, row, on);
        assert_eq!(view.read_with(cx, |view, _| view.panel.hit), 0);
        assert_eq!(
            fills(cx, row).contains(&ink.foreground.opacity(crate::controls::ROW_HOVER)),
            on
        );
    }
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |view, _| {
        assert_eq!(view.panel.section, SECTIONS[section].id);
        assert_eq!(view.panel.cursor, index);
    });
}
