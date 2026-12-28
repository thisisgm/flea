//! Shape one contents result using the listing's shared file marks.
use super::{Block, ContentsState, Prepared};
use crate::g2::file_search::run::{run_in, text_runs, wash_span};
use crate::list::{Metrics, Typeface, END_W};
use crate::{columns::cache::size_text, row};
use gpui::{point, px, size, Bounds, Font, FontFeatures, GlyphRun, Hsla, Pixels, TextRun, Window};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

/// Scale the board's two bands together, including the block pitch used for input.
pub(crate) struct BlockLayout {
    pub(crate) pitch: f32,
    pub(crate) band: f32,
    pub(super) line: f32,
    pub(super) label: Pixels,
    pub(super) end: Pixels,
    pub(super) gap: Pixels,
    metrics: Metrics,
}

impl BlockLayout {
    pub(crate) fn new(face: &Typeface) -> Self {
        // The contents board is drawn at the default 14 px base.
        let scale = f32::from(face.base) / 14.;
        let band = (super::ROW_H * scale).round();
        let line = (super::LINE_H * scale).round();
        let metrics = Metrics::for_typeface(face);
        Self {
            pitch: band + line + (super::BLOCK_PAD * scale).round(),
            band,
            line,
            label: px(metrics.label_x()),
            end: px((END_W * scale).round()),
            gap: px(metrics.gap),
            metrics,
        }
    }

    /// The Dual pane's narrower mark column, so a result's name stands where that pane's folder names do.
    pub(crate) fn for_dual(mut self, dual: bool, body: Pixels) -> Self {
        self.metrics = self.metrics.for_dual(dual, body);
        self.label = px(self.metrics.label_x());
        self
    }

    pub(super) fn mark(&self, left: Pixels, top: Pixels) -> Bounds<Pixels> {
        let Metrics {
            pad, slot, mark, ..
        } = self.metrics;
        let side = px(mark.min(self.band));
        Bounds::new(
            point(
                left + px(pad) + (px(slot) - side) / 2.,
                top + (px(self.band) - side) / 2.,
            ),
            size(side, side),
        )
    }
}

impl ContentsState {
    pub fn apply_settings(&mut self, data: &flea::jsondoc::Json) {
        self.languages =
            data.get("langMarks").and_then(flea::jsondoc::Json::as_bool) != Some(false);
    }

    pub(crate) fn layout(&self) -> BlockLayout {
        BlockLayout::new(&self.typeface).for_dual(self.dual, self.typeface.body)
    }

    pub fn new(typeface: Typeface, words: row::format::Words) -> Self {
        Self {
            languages: true,
            typeface,
            dual: false,
            query: String::new(),
            entries: Default::default(),
            shaped_for: String::new(),
            visible: Vec::new(),
            misses: 0,
            words,
        }
    }
}

// The probe uses the actual runs (including a lifted hit's bold weight).
fn fit<T>(
    value: &str,
    room: Pixels,
    font_size: Pixels,
    shape: impl Fn(usize) -> (GlyphRun, T),
) -> (GlyphRun, T) {
    if room <= px(0.) {
        return shape(0);
    }
    let guess = (f32::from(room) / (f32::from(font_size) * 0.6)) as usize;
    let mut winner = None;
    let cells = row::fit_budget(guess, row::cell_count(value), |cells| {
        let candidate = shape(cells);
        if candidate.0.line().width > room {
            return false;
        }
        winner = Some(candidate);
        true
    });
    winner.unwrap_or_else(|| shape(cells))
}

pub(super) fn prepare(
    block: &Block,
    state: &ContentsState,
    lifted: bool,
    width: Pixels,
    layout: &BlockLayout,
    window: &Window,
) -> Prepared {
    let face = &state.typeface;
    let text = window.text_system();
    let shaped = |value: &str, size: Pixels, runs: Vec<TextRun>| {
        GlyphRun::new(text.layout_line(value, size, &runs, None))
    };
    let plain =
        |value: &str, size: Pixels| shaped(value, size, text_runs(value, None, false, &face.font));
    // The match is in the file, so the name carries no run; its trailing space is the gap before the folder.
    let display = crate::list::outline::display(&block.row);
    let (name, arrow) = row::decorate(row::shown_name(&display.name), display.link.as_deref());
    let rtl = row::filename::is_rtl(&name);
    let name = if rtl { name } else { format!("{name} ").into() };
    let projection = row::filename::Label::new(&name, arrow);
    let size = plain(&size_text(&block.row, None, &state.words), face.caption);
    let room = width - layout.end - layout.label - size.line().width - layout.gap;
    let (name, ()) = fit(&name, room, face.body, |cells| {
        let label = if cells == 0 {
            "".into()
        } else {
            projection.elide(cells, None).0
        };
        let drawn = projection.display(&label).0;
        let drawn = if rtl && !drawn.is_empty() {
            format!("{drawn} ").into()
        } else {
            drawn
        };
        (plain(&drawn, face.body), ())
    });
    let location = flea::bytename::display(&block.location);
    let (location, ()) = fit(&location, room - name.line().width, face.caption, |cells| {
        let path = if cells == 0 {
            "".into()
        } else {
            row::left_elide(&location, cells)
        };
        (plain(&row::filename::display_path(&path), face.caption), ())
    });
    let number = plain(&block.line_no.to_string(), face.caption);
    let line_x = layout
        .label
        .max(px(layout.metrics.pad) + number.line().width + layout.gap);
    let room = width - layout.end - line_x;
    let hit = run_in(&block.line, &state.query)
        .map(|range| row::elide_around(&block.line, block.line.len(), range).1);
    let unjoined = Font {
        features: FontFeatures::disable_ligatures(),
        ..face.font.clone()
    };
    let (line_glyphs, line_run) = fit(&block.line, room, face.caption, |cells| {
        let (line, run) = snippet(&block.line, hit, cells);
        (
            shaped(
                &line,
                face.caption,
                text_runs(&line, run, lifted, &unjoined),
            ),
            run,
        )
    });
    Prepared {
        name,
        location,
        size,
        number,
        line_x,
        wash: wash_span(line_glyphs.line(), line_run, lifted),
        line: line_glyphs,
        mark: row::marks::Mark::for_facts(&block.row, state.languages),
    }
}

type Span = (usize, usize);

/// Keep context next to the match. Near either end the other side gets the spare cells.
fn snippet(text: &str, hit: Option<Span>, cells: usize) -> (Cow<'_, str>, Option<Span>) {
    if cells == 0 {
        return ("".into(), None);
    }
    let Some((start, end)) = hit else {
        return (row::right_elide(text, cells), None);
    };
    if text.len() <= cells {
        return (text.into(), hit);
    }
    let (before, matched, after) = (&text[..start], &text[start..end], &text[end..]);
    let Some(spare) = cells.checked_sub(row::cell_count(matched)) else {
        let mut left = cells;
        let mut kept = 0;
        for cluster in matched.graphemes(true) {
            let Some(rest) = left.checked_sub(row::unit_cells(cluster)) else {
                break;
            };
            left = rest;
            kept += cluster.len();
        }
        return (matched[..kept].into(), Some((0, kept)));
    };
    let head =
        row::cell_count(before).min((spare / 2).max(spare.saturating_sub(row::cell_count(after))));
    let tail = spare - head;
    let prefix = if head == 0 {
        "".into()
    } else {
        row::left_elide(before, head)
    };
    let suffix = if tail == 0 {
        "".into()
    } else {
        row::right_elide(after, tail)
    };
    let at = prefix.len();
    let run = Some((at, at + matched.len()));
    (format!("{prefix}{matched}{suffix}").into(), run)
}

pub(super) fn paint_at(
    run: &GlyphRun,
    x: Pixels,
    top: Pixels,
    height: f32,
    color: Hsla,
    window: &mut Window,
) -> bool {
    let line = run.line();
    let baseline =
        window.pixel_snap(top + (px(height) - line.ascent - line.descent) / 2. + line.ascent);
    window
        .paint_glyph_run(point(x, baseline), run, color)
        .is_ok()
}

#[cfg(test)]
#[test]
fn contents_snippet_balances_context_and_keeps_the_hit_on_grapheme_boundaries() {
    let text = "0123456789R\u{e9}PORTabcdefghij";
    let hit = run_in(text, "r\u{e9}port");
    let (drawn, span) = snippet(text, hit, 14);
    assert_eq!(drawn, "\u{2026}789R\u{e9}PORTabc\u{2026}");
    let (start, end) = span.unwrap();
    assert_eq!(&drawn[start..end], "R\u{e9}PORT");
    assert_eq!(snippet(text, hit, 6).0, "R\u{e9}PORT");
    assert_eq!(snippet(text, hit, 0).0, "");
    let text = "01234567\u{754c}e\u{301}x";
    let hit = run_in(text, "\u{754c}e\u{301}x");
    assert_eq!(snippet(text, hit, 3).0, "\u{754c}e\u{301}");
}

#[cfg(test)]
#[test]
fn contents_large_face_reserves_size_and_six_digit_gutter_before_fitting_a_late_match() {
    use crate::list::bench::{bench_typeface, english, real_cx};
    let mut cx = real_cx();
    let handle = cx.add_window(|_, _| gpui::Empty);
    let mut state = ContentsState::new(
        bench_typeface().at_base(20),
        row::format::Words::from_catalog(&english()),
    );
    state.query = "report".into();
    let mut block = Block {
        row: flea::protocol::RowFacts {
            name: "main.rs".into(),
            size: 123_456,
            mode: 0o100644,
            ..Default::default()
        },
        location: "long/location/".repeat(30),
        line_no: 123_456,
        line: format!("{}Report{}", "prefix ".repeat(40), " suffix".repeat(40)),
    };
    let layout = BlockLayout::new(&state.typeface);
    assert_eq!((layout.band, layout.line, layout.pitch), (44., 29., 79.));
    assert_eq!(super::visible_at(79., 158., 500, layout.pitch), 1..3);
    handle
        .update(&mut cx, |_, window, _| {
            let width = px(540.);
            let shown = prepare(&block, &state, false, width, &layout, window);
            let room = width - layout.label - layout.end - shown.size.line().width - layout.gap;
            assert!(shown.size.line().width > px(0.));
            assert_eq!(shown.name.line().len, "main.rs ".len());
            assert!((1..block.location.len()).contains(&shown.location.line().len));
            assert!(shown.name.line().width + shown.location.line().width <= room);
            assert_eq!(shown.number.line().len, 6);
            assert!(shown.line_x - layout.gap - shown.number.line().width >= px(20.));
            assert!(shown.line_x + shown.line.line().width <= width - layout.end);
            let (start, end) = shown.wash.expect("late match is visible");
            assert!(start > px(0.) && start < end && end < shown.line.line().width);
            block.row.name = "wide-name".repeat(22);
            let narrow = prepare(&block, &state, true, width, &layout, window);
            assert!(narrow.name.line().len < block.row.name.len());
            assert!(narrow.name.line().width + narrow.location.line().width <= room);
            assert!(narrow.line_x + narrow.line.line().width <= width - layout.end);
        })
        .unwrap();
}

#[test]
fn a_blocks_name_stands_on_the_listings_label_column() {
    for text in 9..=20 {
        let face = Typeface::omarchy_default().at_base(text);
        let layout = BlockLayout::new(&face);
        let metrics = Metrics::for_typeface(&face);
        assert_eq!(layout.label, px(metrics.label_x()), "text {text}");
        let half = BlockLayout::new(&face).for_dual(true, face.body);
        let folder = metrics.for_dual(true, face.body);
        assert_eq!(half.label, px(folder.label_x()), "text {text} in Dual");
        let mark = layout.mark(px(0.), px(0.));
        assert!(mark.left() >= px(metrics.pad) && mark.right() <= layout.label);
        assert!(
            mark.top() >= px(0.) && mark.bottom() <= px(layout.band),
            "text {text}"
        );
    }
}
