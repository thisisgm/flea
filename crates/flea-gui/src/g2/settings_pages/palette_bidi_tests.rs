use super::*;

fn assert_washes(
    label: &str,
    search: &str,
    visible_matches: &[&str],
    intervals: usize,
    ellipsized: bool,
) {
    let sources = Sources {
        menus: vec![MenuEntry {
            action: "bidiFixture".into(),
            label: Text::data(label),
            ..Default::default()
        }],
        ..Sources::default()
    };
    let sheet = Sheet::new_palette("default", english(), sources, Eligibility::default());
    let mut app = test_app();
    let (view, cx) = mounted(&mut app, sheet, 560., 510., 20);
    query(&view, cx, search);

    let (wash, expected, glyph_count) = cx.update(|window, cx| {
        let view = view.read(cx);
        assert_eq!(view.sheet.ranked[0].menu_action, "bidiFixture");
        assert_eq!(
            view.sheet.palette_highlight(0).0.len(),
            search.split_whitespace().count()
        );
        let state = if view.sheet.cursor == 0 && view.sheet.browsed {
            2
        } else {
            0
        };
        let ink =
            super::super::Ink::inherited(&window.text_style(), crate::palette::Theme::default());
        let row = super::super::palette::palette_rows(&ink)[state];
        let wash = super::super::palette::match_wash(row.surface, row.accent);
        let layout = view.palette_label_layout.borrow();
        let layout = layout.as_ref().unwrap();
        let text = layout.text();
        if ellipsized {
            assert!(
                text.ends_with('\u{2026}') && !text.contains("X-Q"),
                "{text:?}"
            );
        } else {
            assert_eq!(&*text, label);
        }
        let matches: Vec<_> = visible_matches
            .iter()
            .map(|&part| {
                let start = text.find(part).unwrap();
                start..start + part.len()
            })
            .collect();
        let line = layout.line_layout_for_index(0).unwrap();
        let line = &line.unwrapped_layout;
        let glyphs: Vec<_> = line.runs.iter().flat_map(|run| &run.glyphs).collect();
        let mut cells: Vec<_> = glyphs
            .iter()
            .filter(|glyph| matches.iter().any(|span| span.contains(&glyph.index)))
            .map(|glyph| {
                let x = glyph.position.x;
                let right = glyphs
                    .iter()
                    .map(|other| other.position.x)
                    .filter(|&other| other > x)
                    .fold(line.width, |a, b| a.min(b));
                (x, right)
            })
            .collect();
        cells.sort_by(|a, b| f32::from(a.0).total_cmp(&f32::from(b.0)));
        let mut expected: Vec<(Pixels, Pixels)> = Vec::new();
        for (left, right) in cells {
            if let Some(last) = expected.last_mut()
                && last.1 == left
            {
                last.1 = right;
            } else {
                expected.push((left, right));
            }
        }
        assert_eq!(expected.len(), intervals, "fixture glyphs: {text}");
        let left = layout.bounds().left();
        let device_x = |x| window.pixel_snap(left + x).scale(window.scale_factor()).0;
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(from, to)| (device_x(from), device_x(to)))
            .collect();
        (wash, expected, glyphs.len())
    });

    cx.run_until_parked();
    let (quads, visits) = cx.update(|window, cx| {
        use super::super::super::marks::BIDI_EDGE_VISITS;
        BIDI_EDGE_VISITS.set(0);
        window.refresh();
        window.draw(cx).clear(cx);
        (window.painted_quads(), BIDI_EDGE_VISITS.get())
    });
    let mut painted: Vec<_> = quads
        .iter()
        .filter(|quad| quad.background.as_solid() == Some(wash))
        .map(|quad| (quad.bounds.left().0, quad.bounds.right().0))
        .collect();
    painted.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!(
        "{search}: {glyph_count} displayed glyphs, {visits} edge visits, {} washes",
        painted.len()
    );
    if ellipsized {
        assert_eq!(visits, glyph_count, "one edge visit per displayed glyph");
    }
    assert_eq!(painted, expected, "wash quads");
}

#[test]
fn palette_bidi_mixed_run_paints_two_disjoint_washes() {
    assert_washes("abc-אבג", "c-א", &["c-א"], 2, false);
}

#[test]
fn palette_bidi_long_multi_run_visits_each_displayed_edge_once() {
    let label = format!("abc-אבג def-דהו ghi-זחט jkl-יכל {}X-Q", "wide ".repeat(12));
    assert_washes(
        &label,
        "c-א f-ד i-ז l-י x-q",
        &["c-א", "f-ד", "i-ז", "l-י"],
        8,
        true,
    );
}
