//! Filename presentation after logical wrapping and elision.
use std::borrow::Cow;

use gpui::{canvas, div, point, prelude::*, Div, GlyphRun, LineLayout, Pixels};
use unicode_bidi::{bidi_class, BidiClass};

const RTL_MARK: &str = "\u{200f}";
const LTR_ISOLATE: &str = "\u{2066}";
const POP_ISOLATE: &str = "\u{2069}";

pub(crate) fn is_rtl(name: &str) -> bool {
    if name.is_ascii() {
        return false;
    }
    name.chars()
        .find_map(|ch| match bidi_class(ch) {
            BidiClass::R | BidiClass::AL => Some(true),
            BidiClass::L => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// The last dot and its ASCII extension, when the component has a stem.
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

/// The positions of the controls inserted when shaping a logical label.
#[derive(Clone, Copy, Default)]
pub(crate) struct Indices {
    prefix: usize,
    extensions: [Option<(usize, usize)>; 2],
}

impl Indices {
    pub(crate) fn span(self, (start, end): (usize, usize)) -> (usize, usize) {
        let project = |index, after| {
            let mut extra = self.prefix;
            for (start, end) in self.extensions.into_iter().flatten() {
                extra +=
                    usize::from(index > start || (after && index == start)) * LTR_ISOLATE.len();
                extra += usize::from(index > end || (after && index == end)) * POP_ISOLATE.len();
            }
            index + extra
        };
        (project(start, true), project(end, false))
    }

    pub(crate) fn source(self, index: usize, len: usize) -> usize {
        let mut index = index.saturating_sub(self.prefix);
        for (start, end) in self.extensions.into_iter().flatten() {
            if index >= start {
                index = start.max(index.saturating_sub(LTR_ISOLATE.len()));
            }
            if index >= end {
                index = end.max(index.saturating_sub(POP_ISOLATE.len()));
            }
        }
        index.min(len)
    }
}

/// Use the full filename's direction, even when a wrapped line starts with neutral or Latin text.
pub(crate) fn display(line: &str, rtl: bool) -> (Cow<'_, str>, Indices) {
    if !rtl {
        return (Cow::Borrowed(line), Indices::default());
    }
    display_with_suffix(line, rtl, extension(line))
}

pub(crate) fn display_with_suffix<'a>(
    line: &'a str,
    rtl: bool,
    suffix: Option<&str>,
) -> (Cow<'a, str>, Indices) {
    let end = line.len();
    let extension = suffix
        .filter(|&suffix| line.ends_with(suffix))
        .map(|suffix| (end - suffix.len(), end));
    project(line, rtl, [extension, None])
}

/// A link's decoration can leave the row name's suffix before the arrow.
pub(crate) fn display_link(line: &str, rtl: bool, link: bool) -> (Cow<'_, str>, Indices) {
    if !rtl || !link {
        return display(line, rtl);
    }
    let Some((name, target)) = line.split_once(" -> ") else {
        return display(line, rtl);
    };
    let name = extension(name).map(|ext| (name.len() - ext.len(), name.len()));
    let target = extension(target).map(|ext| (line.len() - ext.len(), line.len()));
    project(line, rtl, [name, target])
}

fn project(
    line: &str,
    rtl: bool,
    extensions: [Option<(usize, usize)>; 2],
) -> (Cow<'_, str>, Indices) {
    if !rtl || line.is_empty() {
        return (Cow::Borrowed(line), Indices::default());
    }
    let prefix = if is_rtl(line) { "" } else { RTL_MARK };
    if prefix.is_empty() && extensions == [None, None] {
        return (Cow::Borrowed(line), Indices::default());
    }
    let mut shown =
        String::with_capacity(line.len() + prefix.len() + extensions.iter().flatten().count() * 6);
    shown.push_str(prefix);
    let mut at = 0;
    for (start, end) in extensions.into_iter().flatten() {
        shown.push_str(&line[at..start]);
        shown.push_str(LTR_ISOLATE);
        shown.push_str(&line[start..end]);
        shown.push_str(POP_ISOLATE);
        at = end;
    }
    shown.push_str(&line[at..]);
    (
        shown.into(),
        Indices {
            prefix: prefix.len(),
            extensions,
        },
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
            shown.push('\u{2067}');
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
            let (label, run) = super::elide_around(stem, cells - suffix.len(), run);
            return (format!("{label}{suffix}").into(), run);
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
    let total = super::cell_count(name);
    let mut best = None;
    let at = super::fit_budget(total, total, |cells| {
        let label = middle_elide(name, cells, true);
        let run = shape(&display(&label, true).0);
        if run.line().width <= width {
            best = Some((label, run));
            true
        } else {
            false
        }
    });
    best.unwrap_or_else(|| {
        let label = middle_elide(name, at, true);
        let run = shape(&display(&label, true).0);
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

/// A logical RTL span can cross visual runs. Use the shaped glyph positions for its bounds.
pub(crate) fn wash(line: &LineLayout, span: (usize, usize), rtl: bool) -> Option<(Pixels, Pixels)> {
    let (start, end) = span;
    if start >= end {
        return None;
    }
    if !rtl {
        return Some((line.x_for_index(start), line.x_for_index(end)));
    }
    let glyphs = || line.runs.iter().flat_map(|run| run.glyphs.iter());
    let mut matched = glyphs()
        .filter(|glyph| (start..end).contains(&glyph.index))
        .map(|glyph| glyph.position.x);
    let first = matched.next()?;
    let (left, last) = matched.fold((first, first), |(left, last), x| (left.min(x), last.max(x)));
    let right = glyphs()
        .map(|glyph| glyph.position.x)
        .filter(|x| *x > last)
        .fold(line.width, |right, x| right.min(x));
    Some((left, right))
}

#[cfg(test)]
#[path = "filename_tests.rs"]
pub(crate) mod tests;
