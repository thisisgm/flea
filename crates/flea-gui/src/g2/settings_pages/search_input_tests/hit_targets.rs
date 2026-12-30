use super::*;

#[gpui::test]
fn compact_settings_targets_accept_both_vertical_edges(cx: &mut TestAppContext) {
    use flea::ui_logic_settings_pages::pages::SECTIONS;
    for body in [9, 10, 12, 14] {
        for bottom in [false, true] {
            let (view, mut cx) = cx.add_window_view(|window, cx| {
                let mut view = SettingsView::new(panel("{}"), cx);
                view.typeface = view.typeface.clone().at_base(body);
                window.focus(&view.focus, cx);
                view
            });
            cx.simulate_resize(gpui::size(px(1100.), px(700.)));
            let click = |cx: &mut gpui::VisualTestContext, id: &str| {
                super::super::scroll_tests::draw(cx);
                let bounds = view.read_with(cx, |view, _| {
                    let bounds = view.probe.bounds(id).unwrap();
                    let mask = view.probe.bounds(&format!("{id}:mask")).unwrap();
                    assert_eq!(bounds.intersect(&mask), bounds, "{body} {id}");
                    assert!(
                        bounds.size.width >= px(24.) && bounds.size.height >= px(24.),
                        "{body} {id}: {bounds:?}"
                    );
                    bounds
                });
                let x = if id == "search-field" {
                    bounds.left() + px(3.)
                } else {
                    bounds.center().x
                };
                let y = if bottom {
                    bounds.bottom() - px(1.)
                } else {
                    bounds.top()
                };
                cx.simulate_click(point(x, y), Modifiers::none());
            };
            click(&mut cx, "search-toggle");
            cx.simulate_keystrokes("t h u m b");
            view.read_with(&cx, |view, _| {
                assert_eq!(view.panel.query.as_deref(), Some("thumb"))
            });
            cx.update(|window, cx| window.blur(cx));
            click(&mut cx, "search-field");
            cx.update(|window, cx| assert!(view.read(cx).focus.is_focused(window)));
            click(&mut cx, "search-clear");
            view.read_with(&cx, |view, _| {
                assert_eq!(view.panel.query.as_deref(), Some(""))
            });
            for section in SECTIONS {
                click(&mut cx, &format!("rail:{}", section.id));
                view.read_with(&cx, |view, _| assert_eq!(view.panel.section, section.id));
            }
            click(&mut cx, "close");
            view.read_with(&cx, |view, _| assert!(view.editor.retired));
        }
    }
}

#[gpui::test]
fn mirrored_settings_search_field_click_and_drag_match_painted_arabic_text(
    cx: &mut TestAppContext,
) {
    // Fits inside the search field without scrolling so mirrored right-alignment shifts text.origin.x.
    const QUERY: &str = "\u{0646}\u{0633}\u{062e}\u{0647}";
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        window.set_layout_mirrored(true);
        let view = SettingsView::new(panel("{}"), cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    cx.simulate_keystrokes("/");
    view.update(&mut cx, |view, cx| {
        view.panel.query_changed(QUERY.to_owned());
        view.flush(cx);
        cx.notify();
    });
    super::super::scroll_tests::draw(&mut cx);
    let (y, physical_left, physical_right, mid) = view.read_with(&cx, |view, _| {
        let drawn = view.editor.drawn.borrow();
        assert_eq!(drawn.line.scroll, px(0.), "unscrolled right-aligned text");
        let text = drawn.bounds.expect("search text bounds");
        let width = drawn.line.run.as_ref().expect("shaped run").line().width;
        // Field::mount translates the unmirrored input box into its mirrored slot.
        let shift = (text.size.width - px(2.) - width).max(px(0.));
        assert!(shift > px(0.), "mirrored text is right-aligned in the slot");
        let slot_left = text.left() - shift;
        let slot_right = slot_left + text.size.width;
        let unit_delta = px(1100.) - (slot_left + slot_right);
        let left = text.left() + unit_delta;
        let right = text.left() + width + unit_delta;
        (text.center().y, left, right, (left + right) / 2.)
    });
    // Under the mirrored window, Field::mount wraps both text paint and mouse listeners
    // in Unmirrored so clicking and dragging over right-aligned text hit the exact run.
    cx.simulate_click(point(physical_left + px(1.), y), Modifiers::none());
    view.read_with(&cx, |view, _| {
        assert_eq!(view.editor.entry.cursor(), 0, "left edge hits run start");
        assert!(view.editor.entry.selected.is_empty());
    });
    cx.simulate_click(point(physical_right - px(1.), y), Modifiers::none());
    view.read_with(&cx, |view, _| {
        assert_eq!(
            view.editor.entry.cursor(),
            QUERY.len(),
            "right edge hits run end"
        );
        assert!(view.editor.entry.selected.is_empty());
    });
    cx.simulate_mouse_down(
        point(physical_left + px(1.), y),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(
        point(mid, y),
        Some(gpui::MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(point(mid, y), gpui::MouseButton::Left, Modifiers::none());
    view.read_with(&cx, |view, _| {
        let selected = &view.editor.entry.selected;
        assert_eq!(selected.start, 0, "drag from left edge anchors at 0");
        assert!(
            selected.end > 0 && selected.end < QUERY.len(),
            "drag to midpoint selects a partial prefix: {selected:?}"
        );
    });
    cx.simulate_mouse_down(
        point(physical_left + px(1.), y),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    cx.simulate_mouse_move(
        point(physical_right - px(1.), y),
        Some(gpui::MouseButton::Left),
        Modifiers::none(),
    );
    cx.simulate_mouse_up(
        point(physical_right - px(1.), y),
        gpui::MouseButton::Left,
        Modifiers::none(),
    );
    view.read_with(&cx, |view, _| {
        assert_eq!(
            view.editor.entry.selected,
            0..QUERY.len(),
            "drag across full span selects whole query"
        );
    });
}
