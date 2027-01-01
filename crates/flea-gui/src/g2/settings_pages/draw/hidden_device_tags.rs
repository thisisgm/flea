//! Borrowed grapheme comparison keys and compact measured unique ID fallback tags.
use flea::ui_logic_settings_pages::pages::{canonical_fold, canonical_fold_untrimmed};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

#[cfg(test)]
thread_local! {
    static GRAPHEME_FOLD_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ALL_FOLD_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(in super::super) fn reset_fold_calls() {
    GRAPHEME_FOLD_CALLS.with(|c| c.set(0));
    ALL_FOLD_CALLS.with(|c| c.set(0));
}

#[cfg(test)]
pub(in super::super) fn grapheme_fold_calls() -> usize {
    GRAPHEME_FOLD_CALLS.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(in super::super) fn all_fold_calls() -> usize {
    ALL_FOLD_CALLS.with(std::cell::Cell::get)
}

fn is_canonical_ascii(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() {
        return true;
    }
    if bytes[0] == b' ' || bytes[bytes.len() - 1] == b' ' {
        return false;
    }
    bytes
        .iter()
        .all(|&b| (0x20..=0x7e).contains(&b) && !b.is_ascii_uppercase())
}

/// Applies `canonical_fold` for comparison keys, borrowing already-canonical ASCII strings directly.
pub(in super::super) fn fold_cow(s: &str) -> Cow<'_, str> {
    if is_canonical_ascii(s) {
        return Cow::Borrowed(s);
    }
    #[cfg(test)]
    ALL_FOLD_CALLS.with(|c| c.set(c.get() + 1));
    Cow::Owned(canonical_fold(s))
}

/// Applies `canonical_fold` for owned comparison keys, skipping normalization on canonical ASCII.
pub(in super::super) fn fold_str(s: &str) -> String {
    fold_cow(s).into_owned()
}

fn is_edge_trim(c: char) -> bool {
    matches!(c, ' ' | '\u{200C}' | '\u{200D}')
}

fn fold_around_ellipsis(s: &str) -> Cow<'_, str> {
    if is_canonical_ascii(s) {
        return Cow::Borrowed(s);
    }
    let folded = fold_cow(s);
    if !folded.contains('\u{2026}') {
        return folded;
    }
    let mut out = String::with_capacity(folded.len());
    for (i, part) in folded.split('\u{2026}').enumerate() {
        if i > 0 {
            out.push('\u{2026}');
        }
        out.push_str(part.trim_matches(is_edge_trim));
    }
    Cow::Owned(out)
}

/// Visual comparison key for a fitted label, folding each segment around `U+2026` at its own edges.
pub(in super::super) fn fold_label_key(s: &str) -> String {
    fold_around_ellipsis(s).into_owned()
}

/// Folds a caption or disambiguator payload after any generated namespace prefix and around `U+2026`.
pub(in super::super) fn fold_caption_payload(s: &str) -> Cow<'_, str> {
    for prefix in ["partuuid:", "uuid:", "device:", "p:", "u:", "d:"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return match fold_around_ellipsis(rest) {
                Cow::Borrowed(_) => Cow::Borrowed(s),
                Cow::Owned(folded) => Cow::Owned(format!("{prefix}{folded}")),
            };
        }
    }
    fold_around_ellipsis(s)
}

/// Visual comparison key for a fitted caption, folding the inner payload before generated `(...)`.
pub(in super::super) fn fold_caption_cow(s: &str) -> Cow<'_, str> {
    if let Some(inner) = s.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        return match fold_caption_payload(inner) {
            Cow::Borrowed(_) => Cow::Borrowed(s),
            Cow::Owned(folded) => Cow::Owned(format!("({folded})")),
        };
    }
    fold_caption_payload(s)
}

/// Owned visual comparison key for a fitted caption, folding the inner payload at its own edges.
pub(in super::super) fn fold_caption_key(s: &str) -> String {
    fold_caption_cow(s).into_owned()
}

fn ensure_grapheme_cached<'a>(g: &'a str, cache: &mut HashMap<&'a str, String>) {
    if !g.is_ascii() && !cache.contains_key(g) {
        #[cfg(test)]
        {
            GRAPHEME_FOLD_CALLS.with(|c| c.set(c.get() + 1));
            ALL_FOLD_CALLS.with(|c| c.set(c.get() + 1));
        }
        cache.insert(g, canonical_fold_untrimmed(g));
    }
}

/// Normalizes all uncached non-ASCII graphemes of one row in a single batched `canonical_fold_untrimmed` call.
pub(in super::super) fn warm_row_graphemes<'a>(
    row: &[&'a str],
    cache: &mut HashMap<&'a str, String>,
) {
    const SEP: char = '\u{001F}';
    let mut pending: Vec<&'a str> = Vec::new();
    let mut seen: HashSet<&'a str> = HashSet::new();
    for &g in row {
        if !g.is_ascii() && !cache.contains_key(g) && seen.insert(g) {
            pending.push(g);
        }
    }
    if pending.is_empty() {
        return;
    }
    if pending.len() == 1 || pending.iter().any(|g| g.contains(SEP)) {
        for g in pending {
            ensure_grapheme_cached(g, cache);
        }
        return;
    }
    let total_len: usize = pending.iter().map(|g| g.len() + 1).sum();
    let mut joined = String::with_capacity(total_len);
    for (i, g) in pending.iter().enumerate() {
        if i > 0 {
            joined.push(SEP);
        }
        joined.push_str(g);
    }
    #[cfg(test)]
    {
        GRAPHEME_FOLD_CALLS.with(|c| c.set(c.get() + 1));
        ALL_FOLD_CALLS.with(|c| c.set(c.get() + 1));
    }
    let folded = canonical_fold_untrimmed(&joined);
    for (g, f) in pending.into_iter().zip(folded.split(SEP)) {
        cache.insert(g, f.to_owned());
    }
}

fn fold_grapheme_from_cache<'a>(
    g: &'a str,
    cache: Option<&'a HashMap<&'a str, String>>,
) -> Cow<'a, str> {
    if g.is_ascii() {
        if g.bytes()
            .any(|b| b.is_ascii_uppercase() || (b.is_ascii_whitespace() && b != b' '))
        {
            return Cow::Owned(
                g.bytes()
                    .map(|b| {
                        if b.is_ascii_whitespace() {
                            b' '
                        } else {
                            b.to_ascii_lowercase()
                        }
                    })
                    .map(char::from)
                    .collect(),
            );
        }
        return Cow::Borrowed(g);
    }
    if let Some(cached) = cache.and_then(|c| c.get(g)) {
        return Cow::Borrowed(cached.as_str());
    }
    #[cfg(test)]
    {
        GRAPHEME_FOLD_CALLS.with(|c| c.set(c.get() + 1));
        ALL_FOLD_CALLS.with(|c| c.set(c.get() + 1));
    }
    Cow::Owned(canonical_fold_untrimmed(g))
}

/// Compares two row graphemes under untrimmed visual folding, warming each row in one batched call on first miss.
pub(in super::super) fn graphemes_eq_in_rows<'a>(
    row_a: &[&'a str],
    idx_a: usize,
    row_b: &[&'a str],
    idx_b: usize,
    cache: &mut HashMap<&'a str, String>,
) -> bool {
    let (a, b) = (row_a[idx_a], row_b[idx_b]);
    if a == b {
        return true;
    }
    if !a.is_ascii() && !cache.contains_key(a) {
        warm_row_graphemes(row_a, cache);
    }
    if !b.is_ascii() && !cache.contains_key(b) {
        warm_row_graphemes(row_b, cache);
    }
    fold_grapheme_from_cache(a, Some(cache)).as_ref()
        == fold_grapheme_from_cache(b, Some(cache)).as_ref()
}

/// Precomputes borrowed folded comparison keys once per grapheme.
#[cfg(test)]
pub(in super::super) fn fold_graphemes<'a>(gs: &[&'a str]) -> Vec<Cow<'a, str>> {
    gs.iter()
        .map(|&g| fold_grapheme_from_cache(g, None))
        .collect()
}

fn format_ordinal(family: usize, n: usize) -> String {
    match family {
        0 => format!("(#{n})"),
        1 => format!("({n})"),
        2 => format!("#{n}"),
        _ => format!("{n}"),
    }
}

/// Progressive caption width budgets on line 1: spare room beside the unelided label, half of
/// line 1 (eliding the label moderately), and full line 1 minus the label floor.
pub(in super::super) fn line1_cap_budgets(
    line1_room: f32,
    full_label_w: f32,
    label_min_w: f32,
    inner_gap: f32,
    slack: f32,
) -> [f32; 3] {
    let spare = (line1_room - full_label_w.ceil() - inner_gap - slack).max(0.);
    let max_cap = (line1_room - label_min_w - inner_gap - slack).max(0.);
    let half_cap = ((line1_room - inner_gap - slack) * 0.5)
        .max(0.)
        .min(max_cap);
    [spare, half_cap, max_cap]
}

/// Tries increasing positive caption budgets on line 1 until `try_fit` returns a fitted `(text, width)`.
pub(in super::super) fn try_line1_budgets(
    budgets: [f32; 3],
    mut try_fit: impl FnMut(f32) -> Option<(String, f32)>,
) -> Option<(String, f32)> {
    let mut tried = 0.0_f32;
    for budget in budgets {
        if budget <= tried {
            continue;
        }
        tried = budget;
        if let Some(hit) = try_fit(budget) {
            return Some(hit);
        }
    }
    None
}

/// Synthesizes a compact measured unique distinguishing tag from a hidden record ID when text spans still tie.
pub(in super::super) fn fit_unique_id_caption(
    id: &str,
    ordinal: usize,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    fit_unique_id_caption_avoiding(id, ordinal, max_w, &HashSet::new(), measure)
}

/// Synthesizes a compact unique distinguishing tag whose visual fold is absent from `avoid`,
/// probing width at most once per ordinal tag family (`(#n)`, `(n)`, `#n`, `n`), returning `None`
/// when no tag family fits within `max_w`.
pub(in super::super) fn fit_unique_id_caption_avoiding(
    id: &str,
    ordinal: usize,
    max_w: f32,
    avoid: &HashSet<&str>,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    if max_w <= 0. {
        return None;
    }
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in id.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    for candidate in [
        format!("(#{hash:08x})"),
        format!("(#{:04x})", hash & 0xffff),
    ] {
        let w = measure(&candidate);
        if w <= max_w
            && (avoid.is_empty() || !avoid.contains(fold_caption_cow(&candidate).as_ref()))
        {
            return Some((candidate, w));
        }
    }
    let start = ordinal.max(1);
    let limit = start.saturating_add(avoid.len() + 65);
    for family in 0..4 {
        let first = format_ordinal(family, start);
        let first_w = measure(&first);
        if first_w > max_w {
            continue;
        }
        if avoid.is_empty() || !avoid.contains(fold_caption_cow(&first).as_ref()) {
            return Some((first, first_w));
        }
        for n in (start + 1)..limit {
            let candidate = format_ordinal(family, n);
            if avoid.contains(fold_caption_cow(&candidate).as_ref()) {
                continue;
            }
            let w = measure(&candidate);
            if w <= max_w {
                return Some((candidate, w));
            }
            break;
        }
    }
    None
}
