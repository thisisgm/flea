//! Shape one contents result using the listing's shared file marks.
use super::{Block, ContentsState, Prepared};
use crate::g2::file_search::run::{run_in, text_runs, wash_span};
use crate::{columns::cache::size_text, row};
use gpui::{point, px, Font, FontFeatures, GlyphRun, Hsla, Pixels, TextRun, Window};

pub(super) fn prepare(
    block: &Block,
    state: &ContentsState,
    lifted: bool,
    cells: usize,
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
    let name = format!(
        "{} ",
        row::decorated_name(&crate::list::outline::display(&block.row))
    );
    let line = right_elide(&block.line, cells);
    let line_run = run_in(&line, &state.query);
    let unjoined = Font {
        features: FontFeatures::disable_ligatures(),
        ..face.font.clone()
    };
    let line_glyphs = shaped(
        &line,
        face.caption,
        text_runs(&line, line_run, lifted, &unjoined),
    );
    Prepared {
        name: plain(&name, face.body),
        location: plain(&flea::bytename::display(&block.location), face.caption),
        size: plain(&size_text(&block.row, None, &state.words), face.caption),
        number: plain(&block.line_no.to_string(), face.caption),
        wash: wash_span(line_glyphs.line(), line_run, lifted),
        line: line_glyphs,
        mark: row::marks::Mark::for_facts(&block.row, state.languages),
    }
}

const ELLIPSIS: char = '\u{2026}';

// A line cut on the right to the cells it has, the board's text-overflow ellipsis on a monospaced face.
fn right_elide(text: &str, cells: usize) -> String {
    if text.chars().count() <= cells {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(cells.saturating_sub(1)).collect();
    cut.push(ELLIPSIS);
    cut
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
