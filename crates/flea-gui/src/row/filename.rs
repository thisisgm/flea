//! Filename presentation after logical wrapping and elision.
use gpui::{canvas, div, point, prelude::*, Div, GlyphRun, Pixels};
use std::borrow::Cow;
use unicode_bidi::{bidi_class, BidiClass};

#[path = "filename_washes.rs"]
mod filename_washes;
pub(crate) use filename_washes::washes;

const RTL_MARK: &str = "\u{200f}";
const LTR_ISOLATE: &str = "\u{2066}";
const RTL_ISOLATE: &str = "\u{2067}";
const POP_ISOLATE: &str = "\u{2069}";

pub(crate) fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(crate) fn is_rtl(name: &str) -> bool {
    !name.is_ascii()
        && name
            .chars()
            .find_map(|ch| match bidi_class(ch) {
                BidiClass::R | BidiClass::AL => Some(true),
                BidiClass::L => Some(false),
                _ => None,
            })
            .unwrap_or(false)
}

/// The last dot and its ASCII extension, when the component has a stem.
// Sample input: "\u{5d0}.tar.gz" yields ".gz".
pub(crate) fn extension(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.rsplit('/').next()?.is_empty()
        || !ext.bytes().all(|ch| ch.is_ascii_graphic() && ch != b'/')
        || !ext.bytes().any(|ch| ch.is_ascii_alphanumeric())
    {
        return None;
    }
    Some(&name[stem.len()..])
}

pub(crate) fn suffix_with_token<'a>(name: &'a str, suffix: &str) -> &'a str {
    let stem = &name[..name.len() - suffix.len()];
    let prefix = stem.trim_end_matches(|ch: char| ch.is_ascii_alphanumeric());
    &name[prefix.len()..]
}

/// The byte positions of controls, at most four per side of a decorated link.
#[derive(Clone, Copy)]
pub(crate) struct Indices([usize; 8]);

impl Default for Indices {
    fn default() -> Self {
        Self([usize::MAX; 8])
    }
}

impl Indices {
    pub(crate) fn span(self, (start, end): (usize, usize)) -> (usize, usize) {
        let n = LTR_ISOLATE.len();
        let before = self.0.iter().take_while(|&&at| at < end).count();
        let through = self.0.iter().take_while(|&&at| at <= start).count();
        (start + through * n, end + before * n)
    }

    pub(crate) fn source(self, mut index: usize, len: usize) -> usize {
        for at in self.0.into_iter().take_while(|&at| at != usize::MAX) {
            if index < at {
                break;
            }
            index = at.max(index.saturating_sub(LTR_ISOLATE.len()));
        }
        index.min(len)
    }
}

/// Use the full filename's direction, even when a wrapped line starts with neutral or Latin text.
pub(crate) fn display(line: &str, rtl: bool) -> (Cow<'_, str>, Indices) {
    display_with_suffix(line, rtl, rtl.then(|| extension(line)).flatten())
}

pub(crate) fn display_with_suffix<'a>(
    line: &'a str,
    rtl: bool,
    suffix: Option<&str>,
) -> (Cow<'a, str>, Indices) {
    if !rtl || line.is_empty() {
        return (Cow::Borrowed(line), Indices::default());
    }
    let mark = (!is_rtl(line)).then_some((0, RTL_MARK));
    let suffix = suffix.filter(|&suffix| line.ends_with(suffix));
    project(
        line,
        mark.into_iter().chain(suffix_controls(line, suffix, 0)),
    )
}

fn suffix_controls(
    line: &str,
    suffix: Option<&str>,
    offset: usize,
) -> impl Iterator<Item = (usize, &'static str)> + Clone + use<> {
    let end = offset + line.len();
    suffix
        .map(|suffix| {
            let suffix = suffix_with_token(line, suffix);
            [(end - suffix.len(), LTR_ISOLATE), (end, POP_ISOLATE)]
        })
        .into_iter()
        .flatten()
}

fn project<'a>(
    line: &'a str,
    controls: impl Iterator<Item = (usize, &'static str)> + Clone,
) -> (Cow<'a, str>, Indices) {
    let extra = controls
        .clone()
        .map(|(_, control)| control.len())
        .sum::<usize>();
    if extra == 0 {
        return (Cow::Borrowed(line), Indices::default());
    }
    let mut shown = String::with_capacity(line.len() + extra);
    let mut indices = Indices::default();
    let mut from = 0;
    for (slot, (at, control)) in controls.enumerate() {
        shown.push_str(&line[from..at]);
        shown.push_str(control);
        indices.0[slot] = at;
        from = at;
    }
    shown.push_str(&line[from..]);
    (shown.into(), indices)
}

pub(crate) const LINK_ARROW: &str = " -> ";

/// A name and optional decoration, with the separator's byte offset supplied by its caller.
#[derive(Clone, Copy)]
pub(crate) struct Label<'a> {
    text: &'a str,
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
        Self { text, link, rtl }
    }

    pub(crate) fn elide(
        self,
        cells: usize,
        run: Option<(usize, usize)>,
    ) -> (Cow<'a, str>, Option<(usize, usize)>) {
        let mut name = self.text;
        if let Some((arrow, _)) = self.link {
            let prefix = &name[..arrow + LINK_ARROW.len()];
            if cells > super::cell_count(prefix) {
                return (super::right_elide(name, cells), run);
            }
            name = &name[..arrow];
            if super::cell_count(name) <= cells {
                let end = super::cut(self.text, cells).map_or(arrow, |(end, _)| end.min(arrow));
                if let Some(run) = run.filter(|&(_, stop)| stop > end) {
                    let budget = cells.saturating_sub(1);
                    let (_, (start, stop)) = super::elide_around(name, cells, run);
                    let matched = &name[start..stop];
                    let width = super::cell_count(matched);
                    if width == budget {
                        return (
                            format!("{matched}\u{2026}").into(),
                            Some((0, matched.len())),
                        );
                    }
                    if width < budget {
                        let (label, marked) = elide_around(name, budget, run, self.rtl);
                        return (format!("{label}\u{2026}").into(), Some(marked));
                    }
                }
                let run =
                    run.and_then(|(start, stop)| (start < end).then_some((start, stop.min(end))));
                return (format!("{}\u{2026}", &name[..end]).into(), run);
            }
        }
        match run {
            Some(run) => {
                let (label, (start, end)) = elide_around(name, cells, run, self.rtl);
                (label, (start < end).then_some((start, end)))
            }
            None => (middle_elide(name, cells, self.rtl), None),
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
                    let suffix = rtl.then(|| elided_suffix(source, side)).flatten();
                    std::iter::once((at, isolate))
                        .chain(suffix_controls(side, suffix, at))
                        .chain(std::iter::once((at + side.len(), POP_ISOLATE)))
                });
                return project(line, controls);
            }
            return display_elided(&self.text[..arrow], line, self.rtl);
        }
        display_elided(self.text, line, self.rtl)
    }
}

/// Retain the direction of a suffix cut by a logical right elision.
// Sample input: "\u{5d0}.abc" shown as "\u{5d0}.a\u{2026}".
fn elided_suffix<'a>(source: &str, line: &'a str) -> Option<&'a str> {
    const ELLIPSIS: char = '\u{2026}';
    if source != line {
        if let (Some(full), Some(prefix)) = (extension(source), line.strip_suffix(ELLIPSIS)) {
            let dot = source.len() - full.len();
            if prefix.len() > dot && source.starts_with(prefix) {
                return Some(&line[dot..]);
            }
        }
    }
    extension(line)
}

pub(crate) fn display_elided<'a>(
    source: &str,
    line: &'a str,
    rtl: bool,
) -> (Cow<'a, str>, Indices) {
    display_with_suffix(
        line,
        rtl,
        rtl.then(|| elided_suffix(source, line)).flatten(),
    )
}

pub(crate) fn isolated(name: &str) -> Cow<'_, str> {
    display(name, is_rtl(name)).0
}

/// Path components keep their own direction in otherwise left-to-right path chrome.
pub(crate) fn display_path(path: &str) -> Cow<'_, str> {
    if path.is_ascii() {
        return Cow::Borrowed(path);
    }
    if !path.contains('/') {
        return isolated(path);
    }
    if !path.split('/').any(is_rtl) {
        return Cow::Borrowed(path);
    }
    let mut shown = String::with_capacity(path.len());
    for (at, component) in path.split('/').enumerate() {
        if at != 0 {
            shown.push('/');
        }
        if is_rtl(component) {
            shown.push_str(RTL_ISOLATE);
            shown.push_str(&display(component, true).0);
            shown.push_str(POP_ISOLATE);
        } else {
            shown.push_str(component);
        }
    }
    shown.into()
}

/// Preserve the whole RTL suffix whenever there is room for it and the ellipsis.
pub(crate) fn middle_elide(name: &str, cells: usize, rtl: bool) -> Cow<'_, str> {
    let keep = cells.saturating_sub(1);
    if !rtl {
        return super::middle_elide(name, cells);
    }
    let Some(suffix) = extension(name) else {
        return super::middle_elide(name, cells);
    };
    if suffix.len() > keep {
        return super::right_elide(name, cells);
    }
    if super::cell_count(name) <= cells {
        return Cow::Borrowed(name);
    }
    let tail = (keep / 2).max(suffix.len());
    super::middle_elide_with(name, keep - tail, tail)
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
        if run.1 <= stem.len() && suffix.len() < cells && super::cell_count(name) > cells {
            let (label, marked) = super::elide_around(stem, cells - suffix.len(), run);
            let (full, (start, end)) = super::elide_around(name, cells, run);
            if marked.1 - marked.0 >= end - start {
                return (format!("{label}{suffix}").into(), marked);
            }
            return (full, (start, end));
        }
    }
    super::elide_around(name, cells, run)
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
    let total = super::cell_count(name);
    let mut best = None;
    let at = super::fit_budget(total, total, |cells| {
        let label = elide(cells);
        let run = shape(&display_elided(name, &label, true).0);
        let fits = run.line().width <= width;
        if fits {
            best = Some((label, run));
        }
        fits
    });
    best.unwrap_or_else(|| {
        let label = elide(at);
        let run = shape(&display_elided(name, &label, true).0);
        (label, run)
    })
}

/// Use the widget's normal text layout for sizing, then fit and shape its RTL filename.
pub(crate) fn caption(parent: Div, name: String) -> Div {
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
                        + (bounds.size.height - line.ascent - line.descent) * 0.5
                        + line.ascent;
                    (run, point(bounds.left(), window.pixel_snap(y)), style.color)
                },
                |_, (run, at, ink), w, _| {
                    let _ = w.paint_glyph_run(at, &run, ink);
                },
            )
            .absolute()
            .inset_0(),
        )
}

#[cfg(test)]
#[path = "filename_tests.rs"]
pub(crate) mod tests;
