//! Filename presentation after logical wrapping and elision.
use std::borrow::Cow;
use unicode_bidi::{bidi_class, BidiClass};

#[path = "filename_layout.rs"]
mod filename_layout;
pub(crate) use filename_layout::{
    caption, elide_around, fit, fit_with, middle_elide, Label, LINK_ARROW,
};

#[path = "filename_washes.rs"]
mod filename_washes;
pub(crate) use filename_washes::washes;

const LTR_MARK: &str = "\u{200e}";
const RTL_MARK: &str = "\u{200f}";
const LTR_ISOLATE: &str = "\u{2066}";
const RTL_ISOLATE: &str = "\u{2067}";
const POP_ISOLATE: &str = "\u{2069}";

pub(crate) fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn strip_bidi_controls(text: &str) -> Cow<'_, str> {
    if text.is_ascii() || !text.contains(is_bidi_control) {
        Cow::Borrowed(text)
    } else {
        text.chars()
            .filter(|&ch| !is_bidi_control(ch))
            .collect::<String>()
            .into()
    }
}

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

/// Keep ASCII words and their separators together within the final path component.
// Sample input: "\u{5d0} a12-xy.mkv" yields "a12-xy.mkv".
pub(crate) fn suffix_with_token<'a>(name: &'a str, suffix: &str) -> &'a str {
    let stem = &name[..name.len() - suffix.len()];
    let start = stem
        .bytes()
        .rposition(|byte| !(b' '..=b'~').contains(&byte) || byte == b'/')
        .map_or(0, |at| at + 1);
    let first = stem.as_bytes()[start..]
        .iter()
        .position(u8::is_ascii_alphanumeric)
        .map_or(stem.len(), |at| start + at);
    &name[first..]
}

fn has_closing_bracket(open: u8, tail: &str) -> bool {
    let close = match open {
        b'(' => ')',
        b'[' => ']',
        b'{' => '}',
        _ => return false,
    };
    tail.contains(close)
}

/// Keep a leading paired bracket with the token when wrapping or measuring.
pub(crate) fn suffix_group<'a>(name: &'a str, extension: &str) -> &'a str {
    let token = suffix_with_token(name, extension);
    let start = name.len() - token.len();
    if token.len() > extension.len()
        && start > 0
        && has_closing_bracket(name.as_bytes()[start - 1], token)
    {
        return &name[start - 1..];
    }
    token
}

/// The byte positions of controls, at most six per side of a decorated link.
#[derive(Clone, Copy)]
pub(crate) struct Indices([usize; 12]);

impl Default for Indices {
    fn default() -> Self {
        Self([usize::MAX; 12])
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
    let suffix = rtl
        .then(|| extension(line).map(|extension| suffix_group(line, extension)))
        .flatten();
    display_with_suffix(line, rtl, suffix)
}

/// Project the suffix chosen by the caller's wrapping or elision budget.
pub(crate) fn display_with_suffix<'a>(
    line: &'a str,
    rtl: bool,
    suffix: Option<&str>,
) -> (Cow<'a, str>, Indices) {
    let suffix = suffix.filter(|&suffix| line.ends_with(suffix));
    display_basename(line, line, rtl, suffix)
}

fn display_basename<'a>(
    line: &'a str,
    basename: &str,
    rtl: bool,
    suffix: Option<&str>,
) -> (Cow<'a, str>, Indices) {
    if !rtl || line.is_empty() {
        return (Cow::Borrowed(line), Indices::default());
    }
    let mark = (!is_rtl(basename)).then_some((0, RTL_MARK));
    project(
        line,
        mark.into_iter().chain(suffix_controls(basename, suffix, 0)),
    )
}

fn suffix_controls(
    line: &str,
    suffix: Option<&str>,
    offset: usize,
) -> impl Iterator<Item = (usize, &'static str)> + Clone + use<> {
    let end = offset + line.len();
    let controls = suffix.map(|suffix| {
        let start = end - suffix.len();
        let bracket = suffix.as_bytes().first().is_some_and(|&open| {
            suffix
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_alphanumeric)
                && has_closing_bracket(open, suffix)
        });
        // Keep the opening bracket in an LTR run while starting the isolate on the letter or digit.
        [
            bracket.then_some((start, LTR_MARK)),
            Some((start + usize::from(bracket), LTR_ISOLATE)),
            Some((end, POP_ISOLATE)),
            bracket.then_some((end, LTR_MARK)),
        ]
    });
    controls.into_iter().flatten().flatten()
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

fn elided_group<'a>(source: &str, line: &'a str) -> Option<&'a str> {
    elided_suffix(source, line).map(|suffix| suffix_group(line, suffix))
}

pub(crate) fn display_elided<'a>(
    source: &str,
    line: &'a str,
    rtl: bool,
) -> (Cow<'a, str>, Indices) {
    display_with_suffix(line, rtl, rtl.then(|| elided_group(source, line)).flatten())
}

pub(crate) fn isolated(name: &str) -> Cow<'_, str> {
    display(name, is_rtl(name)).0
}

/// Path components keep their own direction in otherwise left-to-right path chrome.
pub(crate) fn display_path(path: &str) -> Cow<'_, str> {
    if path.is_ascii() {
        return Cow::Borrowed(path);
    }
    let clean = strip_bidi_controls(path);
    if !clean.contains('/') {
        return match isolated(&clean) {
            Cow::Borrowed(_) => clean,
            Cow::Owned(shown) => shown.into(),
        };
    }
    if !clean.split('/').any(is_rtl) {
        return clean;
    }
    let mut shown = String::with_capacity(clean.len());
    for (at, component) in clean.split('/').enumerate() {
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

#[cfg(test)]
#[path = "filename_tests.rs"]
pub(crate) mod tests;
