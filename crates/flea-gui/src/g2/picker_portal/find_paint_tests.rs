use super::{answer, fixture, listed, press, strip, Fixture, TestAppContext};

#[gpui::test]
fn filter_reserves_one_header_height_and_keeps_its_rule_above_the_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    listed(&mut f, &["alpha.txt", "notes.txt"]);
    press(&mut f, "/", Some("/"));
    for (base, height) in [(14, 30.), (20, 43.)] {
        f.cx.update(|window, cx| {
            cx.set_global(crate::presentation::Fonts::from_sources(
                "",
                "",
                "monospace".into(),
            ));
            cx.set_global(crate::list::Typeface::omarchy_default().at_base(base));
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let header = f.cx.debug_bounds("pk2-header").unwrap();
        let rows = f.cx.debug_bounds("pk2-listing").unwrap();
        let input = f.read(|picker| picker.find.drawn.borrow().bounds.unwrap());
        assert_eq!(header.size.height, gpui::px(height));
        assert_eq!(input.top(), header.bottom());
        assert_eq!(input.bottom() + gpui::px(1.), rows.top());
        assert_eq!(rows.top() - header.bottom(), gpui::px(height));
    }
}

#[gpui::test]
fn short_queries_show_every_glyph_inside_one_focused_strip(cx: &mut TestAppContext) {
    use gpui::px;

    for (query, request) in [("a", 1), ("dxf", 3)] {
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        listed(
            &mut f,
            &["alpha.txt", "drawing.dxf", "notes.txt", "zeta.md"],
        );
        press(&mut f, "/", Some("/"));
        press(&mut f, query, Some(query));
        answer(&mut f, request, query, "0,1");
        assert_eq!(strip(&mut f), Some((query.into(), true, "2".into())));
        let picker = f.picker.clone();
        f.cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let drawn = picker.read(cx).find.drawn.borrow();
            let slot = drawn.bounds.unwrap();
            let scale = window.scale_factor();
            let quads = window.painted_quads();
            assert!(quads.iter().any(|q| {
                q.bounds.top().0 == f32::from(slot.top()) * scale
                    && q.bounds.size.width.0 > f32::from(slot.size.width) * scale
                    && q.border_widths.top.0 > 0.
            }));
            let duplicated = quads.iter().any(|q| {
                q.bounds.left().0 == f32::from(slot.left()) * scale
                    && q.bounds.top().0 == f32::from(slot.top()) * scale
                    && (q.border_widths.top.0 > 0.
                        || q.bounds.size.height.0 == f32::from(slot.size.height) * scale)
            });
            assert!(!duplicated, "{query}: duplicate query border or focus bar");
            let palette = crate::list::Palette::inherited(
                &window.text_style(),
                cx.try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default(),
            );
            let outline = quads
                .iter()
                .find(|quad| {
                    quad.border_color == palette.controls.focus
                        && quad.border_widths == gpui::Edges::all(px(2.).scale(scale))
                        && quad.bounds.contains(&slot.center().scale(scale))
                })
                .expect("query focus outline");
            let ground = quads
                .iter()
                .find(|quad| {
                    quad.border_widths == gpui::Edges::all(px(0.).scale(scale))
                        && quad.bounds.contains(&slot.center().scale(scale))
                        && (quad.bounds.left() - slot.left().scale(scale)).0.abs() <= scale
                        && (quad.bounds.right() - slot.right().scale(scale)).0.abs() <= scale
                })
                .expect("repainted query ground");
            let edge = px(2.).scale(scale);
            assert!(ground.bounds.top() >= outline.bounds.top() + edge);
            assert!(ground.bounds.bottom() <= outline.bounds.bottom() - edge);
            assert!(!picker.read(cx).browse.listing.read(cx).keyboard_focused());
            assert!(
                !quads.iter().any(|quad| {
                    quad.bounds.top() >= outline.bounds.bottom()
                        && quad.bounds.size.width == edge
                        && quad.background.as_solid() == Some(palette.controls.focus)
                }),
                "listing accent edge while typing"
            );
            assert_eq!(drawn.line.scroll, px(0.), "{query}");
            assert!(drawn.line.run.as_ref().unwrap().line().width <= slot.size.width);
        });
    }
}

pub(super) fn text_context() -> TestAppContext {
    TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    )
}

pub(super) fn assert_query_paint(f: &mut Fixture, mirrored: bool, composing: bool) {
    use gpui::px;

    f.cx.update(|window, _| window.activate_window());
    f.cx.run_until_parked();
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        assert_eq!(window.layout_mirrored(), mirrored);
        let picker = picker.read(cx);
        let find = &picker.find;
        let strip = find.strip.borrow();
        assert_eq!(
            strip.text.way_out.as_ref(),
            picker.locale.catalog.tr("filter.esc_clears")
        );
        let laid = strip.laid.unwrap();
        let drawn = find.drawn.borrow();
        let slot = drawn.bounds.unwrap();
        assert_eq!(drawn.line.right_to_left, mirrored);
        let gap = laid.query.left() - laid.mark.right();
        assert!(slot.right() <= laid.way_out.left() - gap);
        let width = drawn.line.run.as_ref().unwrap().line().width;
        assert!(width > slot.size.width, "run {width:?}, slot {slot:?}");
        assert!(laid.summary.is_none());
        if !mirrored {
            assert!(drawn.line.scroll > px(0.));
        }
        let scale = window.scale_factor();
        let scaled = |x| f32::from(x) * scale;
        let dx = if mirrored {
            scaled(window.viewport_size().width - slot.right() - slot.left()).round()
        } else {
            0.
        };
        let left = (scaled(slot.left()) + dx).floor();
        let right = (scaled(slot.right()) + dx).ceil();
        let top = scaled(slot.top());
        let bottom = scaled(slot.bottom());
        let quads = window.painted_quads();
        let mut carets = quads.iter().filter(|quad| {
            quad.bounds.top().0 > top
                && quad.bounds.bottom().0 < bottom
                && quad.bounds.size.height.0 == 13. * scale
                && quad.bounds.size.width.0 == 2. * scale
        });
        let caret = carets.next().expect("painted query caret");
        assert!(carets.next().is_none(), "duplicate static caret");
        assert!(caret.bounds.left().0 >= left && caret.bounds.right().0 <= right);
        assert!(caret.content_mask.bounds.left().0 >= left);
        assert!(caret.content_mask.bounds.right().0 <= right);
        if composing {
            assert!(find.entry.marked.is_some());
            assert!(
                quads.iter().any(|quad| {
                    quad.bounds.size.height.0 == scale
                        && quad.bounds.top().0 > top
                        && quad.bounds.bottom().0 < bottom
                        && quad.content_mask.bounds.left().0 >= left
                        && quad.content_mask.bounds.right().0 <= right
                }),
                "preedit underline is clipped to the query slot"
            );
        }
    });
}
