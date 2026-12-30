//! The Icons page on one grid: every heading, label, card and hint starts on the left rail, every control and value
//! ends on the right rail, the ICONS band wraps its title evenly, a hint sits under its own control and an empty
//! text setting reads a muted None.
use super::choice_tests::{
    draw, drawn, index_of, opened, opened_from, plugin_from, COLOR, EXAMPLE,
};
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::pages::Row;
use gpui::{px, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};

const THEME: &str = "example.file-icons:customTheme";

fn near(a: Pixels, b: Pixels) -> bool {
    (a - b).abs() < px(0.6)
}

fn rows(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext) -> Vec<Row> {
    pane.read_with(cx, |pane, _| pane.page().rows().to_vec())
}

fn part(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    index: usize,
    n: usize,
) -> Bounds<Pixels> {
    drawn(pane, cx, &format!("fact-test:{index}:{n}"))
        .unwrap_or_else(|| panic!("row {index} part {n} is drawn"))
}

#[gpui::test]
fn every_block_shares_the_left_and_right_rails(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    assert!(
        !pane.read_with(&cx, |pane, _| pane.page().gutter()),
        "a page without marks keeps no empty mark column"
    );
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let (left, right) = (frame.left() + px(14.), frame.right() - px(14.));
    let card = drawn(&pane, &mut cx, "preview").expect("the preview card is drawn");
    assert!(
        near(card.left(), left) && near(card.right(), right),
        "card {card:?}"
    );
    let mut seen = (0, 0, 0);
    for (index, row) in rows(&pane, &mut cx).iter().enumerate() {
        let id = row.id().to_owned();
        match row {
            Row::Group { .. } => {
                let title = drawn(&pane, &mut cx, &format!("heading:{id}")).expect("each heading");
                assert!(near(title.left(), left), "heading {id} at {title:?}");
                seen.0 += 1;
            }
            Row::Description { .. } | Row::Hint { .. } => {
                let note = drawn(&pane, &mut cx, &format!("note:{index}")).expect("each note");
                assert!(
                    near(note.left(), frame.left()),
                    "note {index} starts with the row"
                );
            }
            Row::Choice { swatches, .. } if swatches.iter().any(Option::is_some) => {
                let first =
                    drawn(&pane, &mut cx, &format!("chip-all:{index}:0")).expect("the first cell");
                let last = (1..swatches.len())
                    .filter_map(|n| drawn(&pane, &mut cx, &format!("chip-all:{index}:{n}")))
                    .next_back()
                    .expect("the last cell");
                assert!(near(first.left(), left), "{id} strip starts at {first:?}");
                assert!(near(last.right(), right), "{id} strip ends at {last:?}");
                seen.1 += 1;
            }
            Row::Check { .. } | Row::Choice { .. } | Row::Field { .. } | Row::Fact { .. } => {
                let label = part(&pane, &mut cx, index, 1);
                assert!(near(label.left(), left), "{id} label at {label:?}");
                let end = match row {
                    Row::Choice { values, .. } if values.len() > crate::controls::INLINE_MAX => {
                        drawn(&pane, &mut cx, &format!("trigger:{index}"))
                    }
                    Row::Field { .. } => drawn(&pane, &mut cx, &format!("value:{index}")),
                    Row::Fact { value, .. } if value.is_empty() => None,
                    _ => Some(part(&pane, &mut cx, index, 2)),
                };
                if let Some(end) = end {
                    assert!(
                        near(end.right(), right),
                        "{id} ends at {end:?}, not {right:?}"
                    );
                    seen.1 += 1;
                }
            }
            Row::Action { .. } => {
                let label = part(&pane, &mut cx, index, 1);
                assert!(near(label.left(), left), "action {id} label at {label:?}");
                seen.2 += 1;
            }
            _ => {}
        }
    }
    assert!(
        seen.0 == 1 && seen.1 >= 5 && seen.2 == 0,
        "the page was walked: {seen:?}"
    );
}

#[gpui::test]
fn the_icons_band_wraps_its_title_evenly(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    let id = rows(&pane, &mut cx)
        .iter()
        .find_map(|row| {
            matches!(
                row,
                Row::Group {
                    switch: Some(_),
                    ..
                }
            )
            .then(|| row.id().to_owned())
        })
        .expect("the page heads its settings with a switch");
    let band = drawn(&pane, &mut cx, &format!("band:{id}")).expect("the band is drawn");
    let title = drawn(&pane, &mut cx, &format!("heading:{id}")).expect("the title is drawn");
    let (above, below) = (title.top() - band.top(), band.bottom() - title.bottom());
    assert!(
        (above - below).abs() <= px(1.),
        "the band wraps the title evenly: {above:?} above, {below:?} below"
    );
    let row = drawn(&pane, &mut cx, &format!("row:{id}")).expect("the heading row is drawn");
    assert!(
        near(band.bottom(), row.bottom()),
        "the band closes the heading row"
    );
}

#[gpui::test]
fn a_hint_sits_on_its_control_and_apart_from_the_next(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    let caption = pane.read_with(&cx, |pane, _| pane.input_typeface.caption);
    let rows = rows(&pane, &mut cx);
    let mut hints = 0;
    for (index, row) in rows.iter().enumerate() {
        if !matches!(row, Row::Hint { .. }) || index == 0 {
            continue;
        }
        let owner =
            drawn(&pane, &mut cx, &format!("row:{}", rows[index - 1].id())).expect("its control");
        let note = drawn(&pane, &mut cx, &format!("note:{index}")).expect("the hint is drawn");
        assert!(
            near(note.top(), owner.bottom() - px(2.)),
            "hint {index} starts on its control"
        );
        let text = caption * 1.3;
        assert!(
            near(note.size.height, text + px(10.)),
            "hint {index} is one line and 10 px apart from the next row: {note:?}"
        );
        if let Some(next) = rows.get(index + 1) {
            let next = drawn(&pane, &mut cx, &format!("row:{}", next.id()));
            assert!(next.is_none_or(|next| next.top() >= note.bottom()));
        }
        hints += 1;
    }
    assert_eq!(
        hints, 2,
        "Other theme and Prefer app icons each keep one hint"
    );
}

#[gpui::test]
fn an_empty_text_setting_reads_a_muted_none(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    let index = index_of(&pane, &mut cx, THEME);
    let value = drawn(&pane, &mut cx, &format!("value:{index}")).expect("the value is drawn");
    let width = cx.update(|window, cx| {
        let style = window.text_style();
        let size = pane.read(cx).input_typeface.body;
        let shaped = |text: &str| {
            window
                .text_system()
                .shape_line(
                    text.to_owned().into(),
                    size,
                    &[style.to_run(text.len())],
                    None,
                )
                .width
        };
        (shaped("None"), shaped("e.g. MoreWaita"))
    });
    assert!(
        near(value.size.width, width.0),
        "None shows: {value:?} against {width:?}"
    );
    assert!(
        value.size.width < width.1,
        "the placeholder waits for the Edit card"
    );
}

#[gpui::test]
fn a_large_glyph_free_schema_rebuilds_without_a_mark_column(cx: &mut TestAppContext) {
    use super::choice_tests::{opened_from, plugin_from, EXAMPLE};

    let mut plugin = plugin_from(EXAMPLE, None);
    plugin.manifest.kinds = vec!["menu-action".into()];
    plugin.manifest.schema = (0..1000)
        .map(|n| flea::ui_logic_plugin_settings::schema::Field {
            key: format!("f{n}"),
            label: "X".into(),
            hint: String::new(),
            kind: flea::ui_logic_plugin_settings::schema::Kind::Text {
                default: String::new(),
                placeholder: String::new(),
            },
        })
        .collect();
    let (pane, wire, mut cx) = opened_from(cx, plugin, 462., 700.);
    pane.read_with(&cx, |pane, _| {
        assert_eq!(
            pane.page()
                .rows()
                .iter()
                .filter(|row| matches!(row, Row::Field { .. }))
                .count(),
            1000
        );
        assert!(!pane.page().gutter());
    });
    pane.update(&mut cx, |pane, cx| {
        pane.key(super::page::Key::Escape, cx);
        assert!(pane.page().gutter(), "the plugin list has marks");
        super::page_tests::go(&mut pane.page, &wire, "example.file-icons");
        pane.key(super::page::Key::Enter, cx);
        assert!(
            !pane.page().gutter(),
            "the rebuilt schema page is mark-free"
        );
    });
}

fn insets(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> [Pixels; 4] {
    [
        inner.left() - outer.left(),
        outer.right() - inner.right(),
        inner.top() - outer.top(),
        outer.bottom() - inner.bottom(),
    ]
}

#[gpui::test]
fn swatches_keep_equal_insets_and_snapped_origins_at_every_text_size(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened(cx, 805.);
    cx.update(|window, _| window.set_scale_factor(1.));
    let index = index_of(&pane, &mut cx, COLOR);
    for body in 9..=24 {
        for radius in [0., 8.] {
            pane.update(&mut cx, |pane, cx| {
                pane.input_typeface = pane.input_typeface.clone().at_base(body);
                pane.set_tokens(pane.tokens(), radius, cx);
            });
            draw(&mut cx);
            let frame = drawn(&pane, &mut cx, "pane").expect("pane");
            let scale = pane.read_with(&cx, |pane, _| pane.scale());
            let rail = px(scale.of(14.));
            let pad = px(((24. - body as f32) / 2.)
                .ceil()
                .max((5. * body as f32 / 14.).round()));
            let mut cells = Vec::new();
            for n in 0..13 {
                let cell = drawn(&pane, &mut cx, &format!("chip-all:{index}:{n}")).expect("cell");
                let mask = drawn(&pane, &mut cx, &format!("chip-all:{index}:{n}:mask")).unwrap();
                assert_eq!(cell.intersect(&mask), cell);
                assert!(cell.size.width >= px(24.) && cell.size.height >= px(24.));
                let sample = drawn(&pane, &mut cx, &format!("swatch:{index}:{n}")).expect("sample");
                assert_eq!(sample.size, gpui::size(px(body as f32), px(body as f32)));
                assert_eq!(
                    insets(cell, sample),
                    [pad; 4],
                    "size {body}, radius {radius}, cell {n}"
                );
                assert_eq!(cell.left(), px(f32::from(cell.left()).round()));
                assert_eq!(cell.top(), px(f32::from(cell.top()).round()));
                cells.push(cell);
            }
            assert_eq!(cells[0].left(), frame.left() + rail);
            assert_eq!(cells[12].right(), frame.right() - rail);
            let gaps: Vec<_> = cells
                .windows(2)
                .map(|pair| pair[1].left() - pair[0].right())
                .collect();
            assert!(gaps.iter().all(|gap| *gap >= px(0.)));
            assert!(*gaps.iter().max().unwrap() - *gaps.iter().min().unwrap() <= px(1.));
            if [9, 10, 12, 14].contains(&body) {
                let values = match &rows(&pane, &mut cx)[index] {
                    Row::Choice { values, .. } => values.clone(),
                    _ => unreachable!(),
                };
                for bottom in [false, true] {
                    for (n, (cell, value)) in cells.iter().zip(&values).enumerate() {
                        pane.update(&mut cx, |pane, cx| {
                            if let Row::Choice { selected, .. } = &mut pane.page.rows[index] {
                                selected.clone_from(&values[(n + 1) % values.len()]);
                            }
                            cx.notify();
                        });
                        draw(&mut cx);
                        let sent = wire.lines.borrow().len();
                        let y = if bottom {
                            cell.bottom() - px(1.)
                        } else {
                            cell.top()
                        };
                        cx.simulate_click(gpui::point(cell.center().x, y), gpui::Modifiers::none());
                        draw(&mut cx);
                        assert_eq!(wire.lines.borrow().len(), sent + 1);
                        let request = flea::jsondoc::parse(&wire.last()).unwrap();
                        assert_eq!(
                            request.get("value").and_then(|value| value.as_str()),
                            Some(value.as_str())
                        );
                    }
                }
            }
        }
    }
}

#[gpui::test]
fn switches_checkboxes_and_segmented_well_stay_aligned_at_every_text_size(cx: &mut TestAppContext) {
    let plugin = plugin_from(EXAMPLE, Some(r#"{"useDesktopApps":true}"#));
    let (pane, _, mut cx) = opened_from(cx, plugin, 805., 1400.);
    cx.update(|window, _| window.set_scale_factor(1.));
    let all_rows = rows(&pane, &mut cx);
    let heading = all_rows
        .iter()
        .position(|row| {
            matches!(
                row,
                Row::Group {
                    switch: Some(true),
                    ..
                }
            )
        })
        .unwrap();
    let check = all_rows
        .iter()
        .position(|row| matches!(row, Row::Check { on: true, .. }))
        .unwrap();
    let variant_id = "example.file-icons:variant";
    let variant = index_of(&pane, &mut cx, variant_id);
    for body in 10..=24 {
        pane.update(&mut cx, |pane, cx| {
            pane.input_typeface = pane.input_typeface.clone().at_base(body);
            cx.notify();
        });
        draw(&mut cx);
        let track = drawn(&pane, &mut cx, &format!("switch:{heading}")).expect("master switch");
        let thumb =
            drawn(&pane, &mut cx, &format!("switch-thumb:{heading}")).expect("master thumb");
        let [_, right, top, bottom] = insets(track, thumb);
        assert_eq!([right, top, bottom], [px(2.); 3], "switch at size {body}");
        let band = drawn(&pane, &mut cx, &format!("band:{}", all_rows[heading].id())).unwrap();
        let check_row = drawn(&pane, &mut cx, &format!("row:{}", all_rows[check].id())).unwrap();
        let frame = part(&pane, &mut cx, check, 2);
        let tick = drawn(&pane, &mut cx, &format!("checkbox-tick:{check}")).expect("checkbox tick");
        let inset = (frame.size.width - tick.size.width) / 2.;
        assert_eq!(inset, px(f32::from(inset).round()), "size {body}");
        assert_eq!(insets(frame, tick), [inset; 4], "size {body}");
        let variant_row = drawn(&pane, &mut cx, &format!("row:{variant_id}")).unwrap();
        let well = part(&pane, &mut cx, variant, 2);
        let pill = drawn(&pane, &mut cx, &format!("chip-all:{variant}:0")).unwrap();
        let [_, _, top, bottom] = insets(well, pill);
        assert_eq!(top, bottom, "pill at size {body}");
        for (outer, inner) in [(band, track), (check_row, frame), (variant_row, well)] {
            let [_, _, top, bottom] = insets(outer, inner);
            assert_eq!(top, bottom, "size {body}, {inner:?} in {outer:?}");
            assert!(top >= px(0.));
        }
        let expected = match body {
            12 => Some((16., 10., 32., 24., 24.)),
            14 => Some((18., 12., 38., 28., 24.)),
            16 => Some((22., 14., 44., 32., 26.)),
            _ => None,
        };
        if let Some((box_side, tick_side, row_h, well_h, pill_h)) = expected {
            assert_eq!(
                [
                    frame.size.height,
                    tick.size.height,
                    variant_row.size.height,
                    well.size.height,
                    pill.size.height
                ],
                [box_side, tick_side, row_h, well_h, pill_h].map(px),
                "size {body}"
            );
        }
    }
}
