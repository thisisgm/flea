//! The Icons page on one grid: every heading, label, card and hint starts on the left rail, every control and value
//! ends on the right rail, the ICONS band wraps its title evenly, a hint sits under its own control and an empty
//! text setting reads a muted None.
use super::choice_tests::{drawn, index_of, opened};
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
    let (pane, _, cx) = opened(cx, 462.);
    assert!(
        !pane.read_with(cx, |pane, _| pane.page().gutter()),
        "a page without marks keeps no empty mark column"
    );
    let frame = drawn(&pane, cx, "pane").expect("the pane is drawn");
    let (left, right) = (frame.left() + px(14.), frame.right() - px(14.));
    let card = drawn(&pane, cx, "preview").expect("the preview card is drawn");
    assert!(
        near(card.left(), left) && near(card.right(), right),
        "card {card:?}"
    );
    let mut seen = (0, 0, 0);
    for (index, row) in rows(&pane, cx).iter().enumerate() {
        let id = row.id().to_owned();
        match row {
            Row::Group { .. } => {
                let title = drawn(&pane, cx, &format!("heading:{id}")).expect("each heading");
                assert!(near(title.left(), left), "heading {id} at {title:?}");
                seen.0 += 1;
            }
            Row::Description { .. } | Row::Hint { .. } => {
                let note = drawn(&pane, cx, &format!("note:{index}")).expect("each note");
                assert!(
                    near(note.left(), frame.left()),
                    "note {index} starts with the row"
                );
            }
            Row::Choice { swatches, .. } if swatches.iter().any(Option::is_some) => {
                let first =
                    drawn(&pane, cx, &format!("chip-all:{index}:0")).expect("the first cell");
                let last = (1..swatches.len())
                    .filter_map(|n| drawn(&pane, cx, &format!("chip-all:{index}:{n}")))
                    .next_back()
                    .expect("the last cell");
                assert!(near(first.left(), left), "{id} strip starts at {first:?}");
                assert!(near(last.right(), right), "{id} strip ends at {last:?}");
                seen.1 += 1;
            }
            Row::Check { .. } | Row::Choice { .. } | Row::Field { .. } | Row::Fact { .. } => {
                let label = part(&pane, cx, index, 1);
                assert!(near(label.left(), left), "{id} label at {label:?}");
                let end = match row {
                    Row::Choice { values, .. } if values.len() > 4 => {
                        drawn(&pane, cx, &format!("trigger:{index}"))
                    }
                    Row::Field { .. } => drawn(&pane, cx, &format!("value:{index}")),
                    Row::Fact { value, .. } if value.is_empty() => None,
                    _ => Some(part(&pane, cx, index, 2)),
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
                let label = part(&pane, cx, index, 1);
                assert!(near(label.left(), left), "action {id} label at {label:?}");
                seen.2 += 1;
            }
            _ => {}
        }
    }
    assert!(
        seen.0 >= 2 && seen.1 >= 5 && seen.2 >= 1,
        "the page was walked: {seen:?}"
    );
}

#[gpui::test]
fn the_icons_band_wraps_its_title_evenly(cx: &mut TestAppContext) {
    let (pane, _, cx) = opened(cx, 462.);
    let id = rows(&pane, cx)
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
    let band = drawn(&pane, cx, &format!("band:{id}")).expect("the band is drawn");
    let title = drawn(&pane, cx, &format!("heading:{id}")).expect("the title is drawn");
    let (above, below) = (title.top() - band.top(), band.bottom() - title.bottom());
    // The title box sits 1 px low inside its line, as the boards set it.
    assert!(
        (above - below).abs() <= px(2.5),
        "the band wraps the title evenly: {above:?} above, {below:?} below"
    );
    let row = drawn(&pane, cx, &format!("row:{id}")).expect("the heading row is drawn");
    assert!(
        near(band.bottom(), row.bottom()),
        "the band closes the heading row"
    );
}

#[gpui::test]
fn a_hint_sits_on_its_control_and_apart_from_the_next(cx: &mut TestAppContext) {
    let (pane, _, cx) = opened(cx, 462.);
    let caption = pane.read_with(cx, |pane, _| pane.input_typeface.caption);
    let rows = rows(&pane, cx);
    let mut hints = 0;
    for (index, row) in rows.iter().enumerate() {
        if !matches!(row, Row::Hint { .. }) || index == 0 {
            continue;
        }
        let owner =
            drawn(&pane, cx, &format!("row:{}", rows[index - 1].id())).expect("its control");
        let note = drawn(&pane, cx, &format!("note:{index}")).expect("the hint is drawn");
        assert!(
            near(note.top(), owner.bottom()),
            "hint {index} starts on its control"
        );
        let text = caption * 1.5;
        assert!(
            near(note.size.height, text + px(10.)),
            "hint {index} is one line and 10 px apart from the next row: {note:?}"
        );
        if let Some(next) = rows.get(index + 1) {
            let next = drawn(&pane, cx, &format!("row:{}", next.id()));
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
    let (pane, _, cx) = opened(cx, 462.);
    let index = index_of(&pane, cx, THEME);
    let value = drawn(&pane, cx, &format!("value:{index}")).expect("the value is drawn");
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
    let (pane, wire, cx) = opened_from(cx, plugin, 462., 700.);
    pane.read_with(cx, |pane, _| {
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
    pane.update(cx, |pane, cx| {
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
