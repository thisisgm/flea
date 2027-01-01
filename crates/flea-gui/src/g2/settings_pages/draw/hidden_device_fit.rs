//! Measured-width binary-search fitting and multi-span highlight mapping for Hidden Drives rows.
#[cfg(test)]
use unicode_segmentation::UnicodeSegmentation;

#[path = "hidden_device_distinct.rs"]
pub(super) mod distinct;
#[path = "hidden_device_tags.rs"]
pub(super) mod tags;

pub(super) const ELLIPSIS: char = '\u{2026}';

/// A contiguous surviving original character range mapped into a fitted display string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeptSpan {
    pub orig_start: usize,
    pub fitted_start: usize,
    pub len: usize,
}

pub(super) fn full_span(text: &str) -> Vec<KeptSpan> {
    let len = text.chars().count();
    if len == 0 {
        Vec::new()
    } else {
        vec![KeptSpan {
            orig_start: 0,
            fitted_start: 0,
            len,
        }]
    }
}

fn middle_candidate(gs: &[&str], k: usize) -> (String, Vec<KeptSpan>) {
    let n = gs.len();
    let tail_k = if k >= 13 {
        9.min(k)
    } else {
        (k - k / 3).clamp(1, 9).min(k)
    };
    let head_k = k - tail_k;
    let head_raw = gs[..head_k].concat();
    let head = head_raw.trim_end();
    let head_chars = head.chars().count();
    let tail_start = n - tail_k;
    let tail_raw = gs[tail_start..].concat();
    let tail = tail_raw.trim_start();
    let tail_trimmed = tail_raw.chars().count() - tail.chars().count();
    let tail_orig_start: usize = gs[..tail_start]
        .iter()
        .map(|g| g.chars().count())
        .sum::<usize>()
        + tail_trimmed;
    let tail_chars = tail.chars().count();
    let candidate = format!("{head}{ELLIPSIS}{tail}");
    let mut spans = Vec::with_capacity(2);
    if head_chars > 0 {
        spans.push(KeptSpan {
            orig_start: 0,
            fitted_start: 0,
            len: head_chars,
        });
    }
    if tail_chars > 0 {
        spans.push(KeptSpan {
            orig_start: tail_orig_start,
            fitted_start: head_chars + 1,
            len: tail_chars,
        });
    }
    (candidate, spans)
}

fn bsearch_label(
    n: usize,
    max_w: f32,
    mut build: impl FnMut(usize) -> (String, Vec<KeptSpan>),
    measure: &mut impl FnMut(&str) -> f32,
) -> (String, Vec<KeptSpan>) {
    if n <= 1 || max_w <= 0. {
        return (ELLIPSIS.to_string(), Vec::new());
    }
    let (mut lo, mut hi) = (1usize, n - 1);
    let mut best: Option<(String, Vec<KeptSpan>)> = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let (candidate, spans) = build(mid);
        if measure(&candidate) <= max_w {
            best = Some((candidate, spans));
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    best.unwrap_or_else(|| (ELLIPSIS.to_string(), Vec::new()))
}

#[derive(Clone, Copy)]
pub(super) enum LabelElide {
    Middle,
    Prefix,
}

/// Elides pre-segmented `text` (middle or right) using a single binary search.
pub(super) fn fit_label_prepped(
    mode: LabelElide,
    text: &str,
    gs: &[&str],
    full_w: f32,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> (String, Vec<KeptSpan>) {
    if text.is_empty() || full_w <= max_w {
        return (text.to_owned(), full_span(text));
    }
    bsearch_label(
        gs.len(),
        max_w,
        |mid| match mode {
            LabelElide::Middle => middle_candidate(gs, mid),
            LabelElide::Prefix => {
                let raw = gs[..mid].concat();
                let head = raw.trim_end();
                let len = head.chars().count();
                let spans = (len > 0)
                    .then_some(KeptSpan {
                        orig_start: 0,
                        fitted_start: 0,
                        len,
                    })
                    .into_iter()
                    .collect();
                (format!("{head}{ELLIPSIS}"), spans)
            }
        },
        measure,
    )
}

/// Middle-elides `text` into `<head>\u{2026}<tail>` using a single binary search over kept graphemes.
#[cfg(test)]
pub(super) fn fit_middle_text(
    text: &str,
    max_w: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> (String, Vec<KeptSpan>) {
    if text.is_empty() {
        return (String::new(), Vec::new());
    }
    let full_w = measure(text);
    if full_w <= max_w {
        return (text.to_owned(), full_span(text));
    }
    let gs: Vec<&str> = text.graphemes(true).collect();
    fit_label_prepped(LabelElide::Middle, text, &gs, full_w, max_w, &mut measure)
}

/// Remaps a character-indexed search highlight `run` across every surviving span in the fitted string.
/// When a highlight spans an elided middle cut, both surviving prefix and suffix ranges are returned.
pub(super) fn map_elided_runs(
    orig_chars: usize,
    run: (usize, usize),
    spans: &[KeptSpan],
) -> Vec<(usize, usize)> {
    let (start, len) = run;
    let end = start.saturating_add(len).min(orig_chars);
    if len == 0 || start >= end {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(spans.len());
    for span in spans {
        if span.len == 0 {
            continue;
        }
        let lo = start.max(span.orig_start);
        let hi = end.min(span.orig_start + span.len);
        if lo < hi {
            out.push((span.fitted_start + (lo - span.orig_start), hi - lo));
        }
    }
    out
}

pub(super) fn split_caption_ns(disambiguator: &str) -> (&str, &str) {
    for prefix in ["partuuid:", "uuid:", "device:"] {
        if let Some(rest) = disambiguator.strip_prefix(prefix) {
            return (prefix, rest);
        }
    }
    ("", disambiguator)
}

pub(super) fn compact_ns(ns: &str) -> &'static str {
    match ns {
        "partuuid:" => "p:",
        "uuid:" => "u:",
        "device:" => "d:",
        _ => "",
    }
}

#[derive(Clone, Copy)]
pub(super) enum CaptionMode {
    Tail,
    Head,
    Middle,
}

/// Splits a disambiguator once into namespace, core body, elision mode, and original edge ellipses.
pub(super) fn caption_parts(disambiguator: &str) -> (&str, &str, CaptionMode, bool, bool) {
    let (ns, rest) = split_caption_ns(disambiguator);
    let had_lead = rest.starts_with(ELLIPSIS);
    let had_trail = rest.ends_with(ELLIPSIS);
    let (body, mode) = if let Some(b) = rest.strip_prefix(ELLIPSIS) {
        (b.trim_end_matches(ELLIPSIS), CaptionMode::Tail)
    } else if let Some(b) = rest.strip_suffix(ELLIPSIS) {
        (b, CaptionMode::Head)
    } else {
        (rest, CaptionMode::Middle)
    };
    (ns, body, mode, had_lead, had_trail)
}

fn caption_candidate(prefix: &str, gs: &[&str], mode: CaptionMode, keep: usize) -> String {
    match mode {
        CaptionMode::Tail => format!("({prefix}{ELLIPSIS}{})", gs[gs.len() - keep..].concat()),
        CaptionMode::Head => format!("({prefix}{}{ELLIPSIS})", gs[..keep].concat()),
        CaptionMode::Middle => {
            if keep >= gs.len() {
                return format!("({prefix}{})", gs.concat());
            }
            let head_k = keep / 2;
            let head = gs[..head_k].concat();
            let tail = gs[gs.len() - (keep - head_k)..].concat();
            format!("({prefix}{head}{ELLIPSIS}{tail})")
        }
    }
}

fn bsearch_caption_payload(
    prefix: &str,
    gs: &[&str],
    mode: CaptionMode,
    min_keep: usize,
    max_keep: usize,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    if min_keep > max_keep || max_keep == 0 {
        return None;
    }
    let mut lo = min_keep;
    let mut hi = max_keep;
    let mut best = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let candidate = caption_candidate(prefix, gs, mode, mid);
        let w = measure(&candidate);
        if w <= max_w {
            best = Some((candidate, w));
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// Fits a pre-segmented parenthesized disambiguator inside `max_w`, returning `(text, measured_width)`.
pub(super) fn fit_caption_prepped(
    disambiguator: &str,
    ns: &str,
    gs: &[&str],
    mode: CaptionMode,
    full_w: f32,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    if disambiguator.is_empty() {
        return Some((String::new(), 0.));
    }
    if max_w <= 0. {
        return None;
    }
    if full_w <= max_w {
        return Some((format!("({disambiguator})"), full_w));
    }
    if gs.is_empty() {
        return None;
    }
    let max_keep = match mode {
        CaptionMode::Middle => gs.len().saturating_sub(1).max(1),
        CaptionMode::Tail | CaptionMode::Head => gs.len(),
    };
    if !ns.is_empty() {
        let min_full = 4.min(max_keep);
        let probe_full = caption_candidate(ns, gs, mode, min_full);
        let probe_w = measure(&probe_full);
        if probe_w <= max_w {
            return bsearch_caption_payload(ns, gs, mode, min_full + 1, max_keep, max_w, measure)
                .or(Some((probe_full, probe_w)));
        }
        return bsearch_caption_payload(compact_ns(ns), gs, mode, 1, gs.len(), max_w, measure);
    }
    bsearch_caption_payload("", gs, mode, 1, max_keep, max_w, measure)
}

/// Fits a parenthesized disambiguator `({disambiguator})` strictly inside `max_w` using binary search.
#[cfg(test)]
pub(super) fn fit_caption_text(
    disambiguator: &str,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<String> {
    if disambiguator.is_empty() {
        return Some(String::new());
    }
    if max_w <= 0. {
        return None;
    }
    let full = format!("({disambiguator})");
    let full_w = measure(&full);
    if full_w <= max_w {
        return Some(full);
    }
    let (ns, body, mode, _, _) = caption_parts(disambiguator);
    let gs: Vec<&str> = body.graphemes(true).collect();
    fit_caption_prepped(disambiguator, ns, &gs, mode, full_w, max_w, measure).map(|(s, _)| s)
}

#[cfg(test)]
#[path = "hidden_device_r10_tests.rs"]
mod r10_tests;
#[cfg(test)]
#[path = "hidden_device_r11_tests.rs"]
mod r11_tests;
#[cfg(test)]
#[path = "hidden_device_r8_tests.rs"]
mod r8_tests;
#[cfg(test)]
#[path = "hidden_device_room_tests.rs"]
mod room_tests;
#[cfg(test)]
#[path = "hidden_device_fit_tests.rs"]
mod tests;
