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
        window.draw(cx);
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

fn assert_row_paint(
    cx: &mut VisualTestContext,
    row: Bounds<Pixels>,
    fill: gpui::Hsla,
    edge: Option<gpui::Hsla>,
) {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let row = row.scale(scale);
        let quads = window.painted_quads();
        let plate = quads
            .iter()
            .find(|quad| quad.bounds == row && quad.background.as_solid() == Some(fill))
            .expect("the wash covers the row");
        assert_eq!(plate.corner_radii.top_right.0, 0.);
        assert_eq!(plate.corner_radii.bottom_right.0, 0.);
        assert_eq!(
            quads
                .iter()
                .filter(|quad| {
                    edge.is_none_or(|ink| quad.background.as_solid() == Some(ink))
                        && (quad.bounds.origin.x.0 - row.origin.x.0).abs() < scale
                        && quad.bounds.origin.y == row.origin.y
                        && quad.bounds.size.height == row.size.height
                        && (quad.bounds.size.width.0 / scale - 2.).abs() < 0.6
                })
                .count(),
            usize::from(edge.is_some())
        );
    });
}

#[gpui::test]
fn empty_search_paints_its_own_focus_outline_only(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.activate_window();
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    let ink = cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()));
    for side in [Side::Rail, Side::Pane] {
        cx.simulate_keystrokes("tab");
        assert_eq!(view.read_with(&cx, |view, _| view.panel.side), side);
        for keys in ["/", "s backspace"] {
            cx.simulate_keystrokes(keys);
            draw(&mut cx);
            let field = view.read_with(&cx, |view, _| {
                assert_eq!(view.panel.query.as_deref(), Some(""));
                view.probe.bounds("search-field").unwrap()
            });
            cx.update(|window, _| {
                let scale = window.scale_factor();
                let field = field.scale(scale);
                let quads = window.painted_quads();
                let mut outlines = quads
                    .iter()
                    .filter(|quad| quad.border_color == ink.controls.focus);
                let outline = outlines.next().expect("search field focus outline");
                assert_eq!(outline.bounds, field);
                assert_eq!(
                    outline.border_widths,
                    gpui::Edges::all(gpui::ScaledPixels(2. * scale))
                );
                assert!(outlines.next().is_none(), "duplicate outline from {side:?}");
                assert!(!quads.iter().any(|quad| {
                    quad.background.as_solid() == Some(ink.controls.focus)
                        && (quad.bounds.size.width.0 / scale - 2.).abs() < 0.6
                }));
            });
        }
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn head_icons_show_tooltips_below_their_controls(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.activate_window();
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(&mut cx);
    for (part, selector) in [
        ("search-toggle", "flea-tip Find"),
        ("close", "flea-tip Close"),
    ] {
        let control = view.read_with(&cx, |view, _| view.probe.bounds(part).unwrap());
        cx.simulate_mouse_move(control.center(), None, Modifiers::none());
        cx.advance_clock(std::time::Duration::from_millis(700));
        draw(&mut cx);
        let tip = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{part} shows {selector}"));
        assert!(
            tip.top() >= control.bottom() && tip.top() <= control.bottom() + px(4.),
            "{part}: {tip:?} is below {control:?}"
        );
    }
}

#[gpui::test]
fn hover_preserves_the_rail_and_enter_only_moves_into_the_pane(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let mut view = SettingsView::new(panel("{}"), cx);
        view.panel.facts.corner = 8.;
        view.panel.choose("view");
        view.panel.cursor = view
            .panel
            .rows
            .iter()
            .position(|row| row.id == "showGitStatus")
            .unwrap();
        view.panel.reveal();
        window.activate_window();
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(&mut cx);
    let (cursor, focused, other, rail) = view.read_with(&cx, |view, _| {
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
        hover(&mut cx, other, on);
        view.read_with(&cx, |view, _| {
            assert_eq!((view.panel.cursor, view.panel.side), (cursor, Side::Rail));
        });
        assert_eq!(
            fills(&mut cx, other).contains(&crate::controls::row_wash(ink.controls, false, true)),
            on
        );
        assert_eq!(fills(&mut cx, rail), [ink.controls.rail_wash]);
        assert_row_paint(
            &mut cx,
            rail,
            ink.controls.rail_wash,
            Some(ink.controls.focus),
        );
    }
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert_eq!((view.panel.cursor, view.panel.side), (cursor, Side::Pane));
        assert_eq!(view.panel.document().get("highlightToday"), None);
    });
    assert_row_paint(&mut cx, rail, ink.controls.rail_wash, None);
    assert_row_paint(
        &mut cx,
        focused,
        crate::controls::row_wash(ink.controls, true, false),
        Some(ink.controls.focus),
    );
    // GPUI returns to keyboard modality on Enter. Move the pointer to resume hover.
    hover(&mut cx, other, true);
    assert!(fills(&mut cx, other).contains(&crate::controls::row_wash(ink.controls, false, true)));
    hover(&mut cx, focused, true);
    assert_eq!(
        fills(&mut cx, focused),
        [crate::controls::row_wash(ink.controls, true, false)]
    );
    cx.simulate_click(other.center(), Modifiers::none());
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.cursor, cursor + 1);
        assert_eq!(
            view.panel
                .document()
                .get("highlightToday")
                .and_then(flea::jsondoc::Json::as_bool),
            Some(true)
        );
    });
}

#[gpui::test]
fn delete_uses_the_keyboard_favourite_even_after_hovering_another(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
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
    draw(&mut cx);
    let second = view.read_with(&cx, |view, _| {
        let row = view
            .panel
            .rows
            .iter()
            .find(|row| row.favourite == Some(1))
            .unwrap();
        view.probe.bounds(&format!("row:{}", row.id)).unwrap()
    });
    hover(&mut cx, second, true);
    cx.simulate_keystrokes("delete");
    assert!(requests.borrow().is_empty());
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    hover(&mut cx, second, false);
    hover(&mut cx, second, true);
    cx.simulate_keystrokes("delete");
    assert_eq!(*requests.borrow(), [Request::RemoveFavourite(0)]);
}

#[gpui::test]
fn hover_preserves_the_search_hit_opened_by_enter(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.simulate_keystrokes("/ s");
    draw(&mut cx);
    let (section, index) = view.read_with(&cx, |view, _| view.panel.hit_target().unwrap());
    let lines = result_lines(&view, &mut cx);
    let id = (0..lines.len())
        .find(|&at| lone(&lines, at) && lines[at].1.is_some_and(|hit| hit > 0))
        .map(|at| &lines[at].0)
        .unwrap();
    let row = view.read_with(&cx, |view, _| {
        view.probe.bounds(&format!("row:{id}")).unwrap()
    });
    let ink = cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()));
    for on in [false, true] {
        hover(&mut cx, row, on);
        assert_eq!(view.read_with(&cx, |view, _| view.panel.hit), 0);
        assert_eq!(
            fills(&mut cx, row).contains(&crate::controls::row_wash(ink.controls, false, true)),
            on
        );
    }
    cx.simulate_keystrokes("enter");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.section, SECTIONS[section].id);
        assert_eq!(view.panel.cursor, index);
    });
}

#[gpui::test]
fn settings_search_retains_the_enter_target_and_masks_editor_paint_on_blur(
    cx: &mut TestAppContext,
) {
    use crate::presentation::frame_gate;
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("/ s down");
    draw(&mut cx);
    let (hit, section, index) = view.read_with(&cx, |view, _| {
        let (section, index) = view.panel.hit_target().expect("matched query");
        assert!(view.panel.hit > 0);
        (view.panel.hit, section, index)
    });
    let focus_count = |cx: &mut VisualTestContext, active: bool| {
        let ink = cx.update(|window, _| Ink::inherited(&window.text_style(), Default::default()));
        let (scale, quads) = frame_gate::capture(cx);
        let marks = quads
            .iter()
            .filter(|quad| {
                (quad.border_color == ink.controls.focus
                    && quad.border_widths == gpui::Edges::all(px(2.).scale(scale)))
                    || (quad.background.as_solid() == Some(ink.controls.focus)
                        && quad.bounds.size.width == px(2.).scale(scale))
            })
            .count();
        assert_eq!(marks, usize::from(active));
        view.read_with(cx, |view, _| {
            assert_eq!(view.editor.drawn.borrow().caret.is_some(), active);
        });
    };
    for active in [true, false, true] {
        if active {
            cx.update(|window, _| window.activate_window());
        } else {
            cx.deactivate_window();
        }
        focus_count(&mut cx, active);
        view.read_with(&cx, |view, _| {
            assert_eq!(view.panel.query.as_deref(), Some("s"));
            assert_eq!(view.panel.hit, hit);
        });
    }
    cx.simulate_keystrokes("enter");
    view.read_with(&cx, |view, _| {
        assert_eq!(view.panel.section, SECTIONS[section].id);
        assert_eq!(view.panel.cursor, index);
    });
    cx.simulate_keystrokes("/ z z z z z z");
    draw(&mut cx);
    view.read_with(&cx, |view, _| {
        assert!(view.panel.results.is_empty());
        assert!(view.probe.bounds("search-empty").is_some());
    });
    focus_count(&mut cx, true);
    cx.deactivate_window();
    focus_count(&mut cx, false);
}
