//! The rail's current place, painted by the real producer: HIG trash and rail-favorites draw `.rr.place` as --sel with no edge.
use super::producer::Producer;
use crate::palette::Theme;
use gpui::{div, prelude::*, Context, Hsla, Quad, TestAppContext, Window};
use std::sync::Arc;

// Sample input: the HIG boards' --bg, --surface, --fg and --accent.
const BOARD: &str =
    "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'";

struct Sized(gpui::Entity<Producer>);

impl Render for Sized {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(gpui::px(192.))
            .h(gpui::px(600.))
            .child(self.0.clone())
    }
}

fn mount(
    cx: &mut TestAppContext,
    theme: Theme,
) -> (gpui::Entity<Producer>, &mut gpui::VisualTestContext) {
    cx.update(|cx| cx.set_global(theme));
    let state = flea::jsondoc::parse(r#"{"places":{"showHome":true,"showTrash":true}}"#).unwrap();
    let (parent, view) = cx.add_window_view(|_, cx| {
        Sized(cx.new(|cx| {
            let mut producer = Producer::new(
                Arc::new(crate::test_catalogs::english()),
                &state,
                "/bin/false".into(),
                cx,
            );
            producer.set_polling(true, cx);
            producer
        }))
    });
    let producer = parent.read_with(view, |parent, _| parent.0.clone());
    view.run_until_parked();
    draw(view);
    (producer, view)
}

fn draw(view: &mut gpui::VisualTestContext) {
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

/// Paints the rail with the first row as the place and returns the quads inside that row.
fn place_quads(cx: &mut TestAppContext, focused: bool, mark: bool) -> (Theme, Vec<Quad>, f32) {
    let theme = Theme::from_text(BOARD);
    let (producer, view) = mount(cx, theme);
    let first = producer.read_with(view, |producer, _| producer.laid.borrow().rows[0].index);
    producer.update(view, |producer, cx| {
        let mut model = producer.model.borrow_mut();
        model.lit = Some(first);
        model.cursor = Some(first);
        model.focused = focused;
        model.pointer_focus = false;
        model.mark_focused = mark;
        drop(model);
        cx.notify();
    });
    draw(view);
    let row = producer.read_with(view, |producer, _| producer.laid.borrow().rows[0].rect);
    let (quads, scale) = view.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let (x, y) = (
                    quad.bounds.origin.x.0 / scale,
                    quad.bounds.origin.y.0 / scale,
                );
                (x - row.x).abs() <= 1. && (y - row.y).abs() <= 1.
            })
            .collect();
        (quads, scale)
    });
    (theme, quads, scale)
}

#[gpui::test]
fn current_place_stays_in_the_leading_gutter_when_focus_moves(cx: &mut TestAppContext) {
    use crate::{list, palette::color};
    for text in [
        "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'\ndark_background='#13141c'",
        "background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e3e4e8'",
    ] {
        let theme = Theme::from_text(text);
        let (producer, view) = mount(cx, theme);
        let row = producer.read_with(view, |p, _| p.laid.borrow().rows[0].rect);
        for mirrored in [false, true] {
            view.update(|window, cx| {
                window.set_layout_mirrored(mirrored);
                cx.set_global(list::hover_wash::HoverWash(true));
            });
            for (focused, cursor, hovered) in [
                (false, 1, None),
                (false, 1, Some(0)),
                (true, 0, Some(0)),
                (true, 1, Some(1)),
            ] {
                producer.update(view, |p, cx| {
                    let mut model = p.model.borrow_mut();
                    model.lit = Some(0);
                    model.cursor = Some(cursor);
                    model.focused = focused;
                    model.hovered = hovered;
                    cx.notify();
                });
                draw(view);
                view.update(|window, _| {
                    let scale = window.scale_factor();
                    let marks: Vec<_> = window
                        .painted_quads()
                        .into_iter()
                        .filter(|q| {
                            q.background.as_solid() == Some(theme.foreground)
                                && (q.bounds.size.width.0 / scale - 6.).abs() < 0.5
                                && (q.bounds.size.height.0 / scale - 6.).abs() < 0.5
                        })
                        .collect();
                    assert_eq!(marks.len(), 1);
                    let mark = &marks[0];
                    let x = mark.bounds.origin.x.0 / scale;
                    let leading = if mirrored {
                        f32::from(window.viewport_size().width) - x - 6.
                    } else {
                        x
                    };
                    assert!(leading > row.x + 2. && leading + 6. < row.x + 14.);
                    let center = mark.bounds.origin.y.0 / scale + 3.;
                    assert!((center - row.y - row.height / 2.).abs() <= 0.5);
                    let surface = color(theme.surface);
                    let base = if hovered == Some(0) {
                        color(theme.foreground.opacity(list::HOVER)).over(surface)
                    } else {
                        surface
                    };
                    let ground = if !focused {
                        color(theme.foreground.opacity(list::GREY_CURSOR)).over(base)
                    } else if cursor == 0 {
                        color(theme.accent.opacity(list::CURSOR_WASH)).over(base)
                    } else {
                        base
                    };
                    let ink = color(mark.background.as_solid().unwrap());
                    assert!(flea::theme::ratio(ink, ground.quantized()) >= 3.);
                });
            }
        }
    }
}

fn edges(quads: &[Quad], ink: Hsla, scale: f32) -> usize {
    quads
        .iter()
        .filter(|quad| {
            quad.background.as_solid() == Some(ink) && quad.bounds.size.width.0 / scale <= 2.5
        })
        .count()
}

#[gpui::test]
fn the_place_has_no_accent_edge_while_the_list_holds_the_keyboard(cx: &mut TestAppContext) {
    let (theme, quads, scale) = place_quads(cx, false, false);
    let grey = theme.foreground.opacity(crate::list::GREY_CURSOR);
    assert!(
        quads
            .iter()
            .any(|quad| quad.background.as_solid() == Some(grey)),
        "the place keeps --sel"
    );
    assert_eq!(
        edges(&quads, theme.accent_frame, scale),
        0,
        "HIG .rr.place draws no accent edge"
    );
}

#[gpui::test]
fn the_rail_cursor_keeps_its_accent_edge_while_the_rail_holds_the_keyboard(
    cx: &mut TestAppContext,
) {
    let (theme, quads, scale) = place_quads(cx, true, false);
    assert_eq!(
        edges(&quads, theme.accent_frame, scale),
        1,
        "HIG .rr.cur draws the 2px accent-frame edge"
    );
}

// EY-105: with the keyboard on the row's eject mark, v0.3.12 turns the row behind it to the grey cursor ground.
#[gpui::test]
fn the_cursor_row_turns_grey_while_its_eject_mark_holds_the_keyboard(cx: &mut TestAppContext) {
    let (theme, quads, _) = place_quads(cx, true, true);
    let grey = theme.foreground.opacity(crate::list::GREY_CURSOR);
    let wash = theme.accent.opacity(crate::list::CURSOR_WASH);
    assert!(
        quads
            .iter()
            .any(|quad| quad.background.as_solid() == Some(grey)),
        "the row takes the grey cursor ground"
    );
    assert!(
        !quads
            .iter()
            .any(|quad| quad.background.as_solid() == Some(wash)),
        "the row drops the accent wash"
    );
}

// EY-565: v0.3.12 SidebarRow.qml keeps the 2px accent edge on the cursor row while its eject mark holds the keyboard.
#[gpui::test]
fn fix_views_2_ey565_the_cursor_row_keeps_its_edge_while_its_eject_mark_holds_the_keyboard(
    cx: &mut TestAppContext,
) {
    let (theme, quads, scale) = place_quads(cx, true, true);
    assert_eq!(
        edges(&quads, theme.accent_frame, scale),
        1,
        "the edge stays over the grey cursor ground"
    );
}
