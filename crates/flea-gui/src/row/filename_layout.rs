//! Single-line filename labels, link decoration, and elision.
use super::{
    display_basename, display_elided, elided_group, extension, is_rtl, project, suffix_controls,
    suffix_group, Indices, LTR_ISOLATE, POP_ISOLATE, RTL_ISOLATE,
};
use crate::row;
use gpui::{canvas, div, point, prelude::*, Div, GlyphRun, Pixels};
use std::borrow::Cow;

pub(crate) const LINK_ARROW: &str = " -> ";

/// A name and optional decoration, with the separator's byte offset supplied by its caller.
#[derive(Clone, Copy)]
pub(crate) struct Label<'a> {
    text: &'a str,
    arrow: Option<usize>,
    link: Option<(usize, bool)>,
    pub(crate) rtl: bool,
}

impl<'a> Label<'a> {
    // Sample input: "\u{5d0}.mkv -> /tmp/a.txt", with arrow at byte 6.
    pub(crate) fn new(text: &'a str, arrow: Option<usize>) -> Self {
        let rtl = is_rtl(arrow.map_or(text, |at| &text[..at]));
        let link = arrow.and_then(|at| {
            let target_rtl = is_rtl(&text[at + LINK_ARROW.len()..]);
            (rtl || target_rtl).then_some((at, target_rtl))
        });
        Self {
            text,
            arrow,
            link,
            rtl,
        }
    }

    pub(crate) fn elide(
        self,
        cells: usize,
        run: Option<(usize, usize)>,
    ) -> (Cow<'a, str>, Option<(usize, usize)>) {
        let (label, run, _) = self.elide_with_target(cells, run);
        (label, run)
    }

    /// Elide the label and carry the exact byte offset where surviving target text begins, or `None` when no target survives.
    pub(crate) fn elide_with_target(
        self,
        cells: usize,
        run: Option<(usize, usize)>,
    ) -> (Cow<'a, str>, Option<(usize, usize)>, Option<usize>) {
        if let Some((arrow, _)) = self.link {
            let prefix = &self.text[..arrow + LINK_ARROW.len()];
            if cells > row::cell_count(prefix) {
                let drawn = row::right_elide(self.text, cells);
                let target = (arrow > 0 && arrow < drawn.len()).then_some(arrow);
                return (drawn, run, target);
            }
            let name = &self.text[..arrow];
            if row::cell_count(name) <= cells {
                let end = row::cut(self.text, cells).map_or(arrow, |(end, _)| end.min(arrow));
                if let Some(run) = run.filter(|&(_, stop)| stop > end) {
                    let budget = cells.saturating_sub(1);
                    let (_, (start, stop)) = row::elide_around(name, cells, run);
                    let matched = &name[start..stop];
                    let width = row::cell_count(matched);
                    if width == budget {
                        return (
                            format!("{matched}\u{2026}").into(),
                            Some((0, matched.len())),
                            None,
                        );
                    }
                    if width < budget {
                        let (label, marked) = elide_around(name, budget, run, self.rtl);
                        return (format!("{label}\u{2026}").into(), Some(marked), None);
                    }
                }
                let run =
                    run.and_then(|(start, stop)| (start < end).then_some((start, stop.min(end))));
                let drawn: Cow<'a, str> = format!("{}\u{2026}", &name[..end]).into();
                let target = (end == arrow && arrow > 0 && arrow < drawn.len()).then_some(arrow);
                return (drawn, run, target);
            }
            // The target disappeared completely; elide only the filename with no target boundary.
            return match run {
                Some(run) => {
                    let (label, (start, end)) = elide_around(name, cells, run, self.rtl);
                    (label, (start < end).then_some((start, end)), None)
                }
                None => (middle_elide(name, cells, self.rtl), None, None),
            };
        }
        if self.rtl {
            return match run {
                Some(run) => {
                    let (label, (start, end)) = elide_around(self.text, cells, run, true);
                    (label, (start < end).then_some((start, end)), None)
                }
                None => (middle_elide(self.text, cells, true), None, None),
            };
        }
        match run {
            Some(run) => {
                let (label, (start, end), target) =
                    row::elide_around_at(self.text, cells, run, self.arrow);
                (label, (start < end).then_some((start, end)), target)
            }
            None => {
                let (label, target) = row::middle_elide_at(self.text, cells, self.arrow);
                (label, None, target)
            }
        }
    }

    pub(crate) fn display<'b>(self, line: &'b str) -> (Cow<'b, str>, Indices) {
        if let Some((arrow, target_rtl)) = self.link {
            let target_at = arrow + LINK_ARROW.len();
            if line.starts_with(&self.text[..target_at]) {
                let sides = [
                    (&line[..arrow], &self.text[..arrow], self.rtl, 0),
                    (
                        &line[target_at..],
                        &self.text[target_at..],
                        target_rtl,
                        target_at,
                    ),
                ];
                let controls = sides.into_iter().flat_map(|(side, source, rtl, at)| {
                    let isolate = if rtl { RTL_ISOLATE } else { LTR_ISOLATE };
                    let suffix = rtl.then(|| elided_group(source, side)).flatten();
                    std::iter::once((at, isolate))
                        .chain(suffix_controls(side, suffix, at))
                        .chain(std::iter::once((at + side.len(), POP_ISOLATE)))
                });
                return project(line, controls);
            }
            let source = &self.text[..arrow];
            if self.rtl
                && let (Some(extension), Some(basename)) =
                    (extension(source), line.strip_suffix('\u{2026}'))
            {
                // The full suffix survived the cut. Close its isolate before the target marker.
                if basename.ends_with(extension) {
                    let suffix = suffix_group(basename, extension);
                    return display_basename(line, basename, true, Some(suffix));
                }
            }
            return display_elided(source, line, self.rtl);
        }
        display_elided(self.text, line, self.rtl)
    }
}

/// Preserve the whole RTL suffix whenever there is room for it and the ellipsis.
pub(crate) fn middle_elide(name: &str, cells: usize, rtl: bool) -> Cow<'_, str> {
    let keep = cells.saturating_sub(1);
    if !rtl {
        return row::middle_elide(name, cells);
    }
    let Some(suffix) = extension(name) else {
        return row::middle_elide(name, cells);
    };
    if suffix.len() > keep {
        return row::right_elide(name, cells);
    }
    if row::cell_count(name) <= cells {
        return Cow::Borrowed(name);
    }
    let tail = (keep / 2).max(suffix.len());
    row::middle_elide_with(name, keep - tail, tail)
}

/// Keep a matched stem and a complete suffix whenever they fit together.
pub(crate) fn elide_around(
    name: &str,
    cells: usize,
    run: (usize, usize),
    rtl: bool,
) -> (Cow<'_, str>, (usize, usize)) {
    if let Some(suffix) = rtl.then(|| extension(name)).flatten() {
        let stem = &name[..name.len() - suffix.len()];
        if run.1 <= stem.len() && suffix.len() < cells && row::cell_count(name) > cells {
            let (label, marked) = row::elide_around(stem, cells - suffix.len(), run);
            let (full, (start, end)) = row::elide_around(name, cells, run);
            if marked.1 - marked.0 >= end - start {
                return (format!("{label}{suffix}").into(), marked);
            }
            return (full, (start, end));
        }
    }
    row::elide_around(name, cells, run)
}

/// Measure fitted RTL labels after inserting their controls.
pub(crate) fn fit<'a>(
    name: &'a str,
    width: Pixels,
    shape: impl Fn(&str) -> GlyphRun,
) -> (Cow<'a, str>, GlyphRun) {
    fit_with(name, width, shape, |cells| middle_elide(name, cells, true))
}

pub(crate) fn fit_with<'a>(
    name: &'a str,
    width: Pixels,
    shape: impl Fn(&str) -> GlyphRun,
    elide: impl Fn(usize) -> Cow<'a, str>,
) -> (Cow<'a, str>, GlyphRun) {
    let total = row::cell_count(name);
    let mut best = None;
    let at = row::fit_budget(total, total, |cells| {
        let label = elide(cells);
        let run = shape(&display_elided(name, &label, true).0);
        if run.line().width <= width {
            best = Some((label, run));
            true
        } else {
            false
        }
    });
    best.unwrap_or_else(|| {
        let label = elide(at);
        let run = shape(&display_elided(name, &label, true).0);
        (label, run)
    })
}

/// Use the widget's normal text layout for sizing, then fit and shape its RTL filename.
pub(crate) fn caption(parent: Div, name: String) -> Div {
    let name = match super::strip_bidi_controls(&name) {
        Cow::Borrowed(_) => name,
        Cow::Owned(clean) => clean,
    };
    if !is_rtl(&name) {
        return parent.child(name);
    }
    parent
        .relative()
        .child(div().invisible().child(name.clone()))
        .child(
            canvas(
                move |bounds, window, _| {
                    let style = window.text_style();
                    let size = style.font_size.to_pixels(window.rem_size());
                    let text = window.text_system();
                    let (_, run) = fit(&name, bounds.size.width, |label| {
                        let style = style.to_run(label.len());
                        GlyphRun::new(text.layout_line(label, size, &[style], None))
                    });
                    let line = run.line();
                    let y = bounds.top()
                        + (bounds.size.height - line.ascent - line.descent) / 2.
                        + line.ascent;
                    (run, point(bounds.left(), window.pixel_snap(y)), style.color)
                },
                |_, (run, origin, ink), window, _| {
                    let _ = window.paint_glyph_run(origin, &run, ink);
                },
            )
            .absolute()
            .inset_0(),
        )
}
