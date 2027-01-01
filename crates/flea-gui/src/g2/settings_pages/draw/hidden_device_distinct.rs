//! Pre-segmented sibling-distinctness window fitting for colliding hidden-drive labels and captions.
use super::{compact_ns, tags, KeptSpan, ELLIPSIS};
use std::collections::HashMap;

fn differing_span<'a>(
    gs: &[&'a str],
    others: &[&[&'a str]],
    cache: &mut HashMap<&'a str, String>,
) -> (usize, usize) {
    let n = gs.len();
    if n == 0 {
        return (0, 0);
    }
    let mut union_start = n;
    let mut union_end = 0usize;
    for &other in others {
        if std::ptr::eq(gs.as_ptr(), other.as_ptr()) && gs.len() == other.len() {
            continue;
        }
        let min_len = n.min(other.len());
        let mut pref = 0;
        while pref < min_len && tags::graphemes_eq_in_rows(gs, pref, other, pref, cache) {
            pref += 1;
        }
        if pref == min_len && n == other.len() {
            continue;
        }
        let mut suff = 0;
        while pref + suff < min_len
            && tags::graphemes_eq_in_rows(gs, n - 1 - suff, other, other.len() - 1 - suff, cache)
        {
            suff += 1;
        }
        let (s, e) = if pref < n - suff {
            (pref, n - suff)
        } else {
            let at = pref.min(n - 1);
            (at, (at + 1).min(n))
        };
        union_start = union_start.min(s);
        union_end = union_end.max(e);
    }
    if union_start < union_end {
        (union_start, union_end)
    } else {
        (0, 1.min(n))
    }
}

fn is_sep(g: &str) -> bool {
    matches!(g, "-" | "_" | "/" | " " | "." | ":")
}

fn token_bounds(gs: &[&str], start: usize, end: usize) -> (usize, usize) {
    let n = gs.len();
    let mut tok_start = start.min(n);
    while tok_start > 0 && !is_sep(gs[tok_start - 1]) {
        tok_start -= 1;
    }
    let mut tok_end = end.min(n);
    while tok_end < n && !is_sep(gs[tok_end]) {
        tok_end += 1;
    }
    (tok_start, tok_end)
}

fn window_slice_bounds(
    gs: &[&str],
    diff: (usize, usize),
    k: usize,
    had_lead: bool,
    had_trail: bool,
) -> (usize, usize) {
    let n = gs.len();
    let k = k.clamp(1, n);
    let (diff_start, diff_end) = diff;
    let start = if !had_lead && diff_end <= k {
        0
    } else if !had_trail && n.saturating_sub(diff_start) <= k {
        n - k
    } else {
        let (tok_start, tok_end) = token_bounds(gs, diff_start, diff_end);
        let tok_len = tok_end.saturating_sub(tok_start);
        let diff_len = diff_end.saturating_sub(diff_start);
        if tok_len <= k {
            let slack = k - tok_len;
            tok_start.saturating_sub(slack / 2).min(n - k)
        } else if k >= diff_len {
            let slack = k - diff_len;
            diff_start.saturating_sub(slack.div_ceil(2)).min(n - k)
        } else {
            diff_start.min(n - k)
        }
    };
    (start, (start + k).min(n))
}

fn label_window_candidate(gs: &[&str], diff: (usize, usize), k: usize) -> (String, Vec<KeptSpan>) {
    let n = gs.len();
    let (start, end) = window_slice_bounds(gs, diff, k, false, false);
    let raw = gs[start..end].concat();
    let lead_trimmed = if start > 0 {
        raw.chars().count() - raw.trim_start().chars().count()
    } else {
        0
    };
    let after_lead = if start > 0 { raw.trim_start() } else { &raw };
    let trimmed = if end < n {
        after_lead.trim_end()
    } else {
        after_lead
    };
    let lead = if start > 0 {
        ELLIPSIS.to_string()
    } else {
        String::new()
    };
    let trail = if end < n {
        ELLIPSIS.to_string()
    } else {
        String::new()
    };
    let orig_start: usize =
        gs[..start].iter().map(|g| g.chars().count()).sum::<usize>() + lead_trimmed;
    let len = trimmed.chars().count();
    let fitted_start = usize::from(start > 0);
    let spans = if len > 0 {
        vec![KeptSpan {
            orig_start,
            fitted_start,
            len,
        }]
    } else {
        Vec::new()
    };
    (format!("{lead}{trimmed}{trail}"), spans)
}

/// Builds a measured fitted label centered on the differing grapheme span against pre-segmented siblings.
pub(in super::super) fn fit_distinct_label_prepped<'a>(
    gs: &[&'a str],
    others: &[&[&'a str]],
    cache: &mut HashMap<&'a str, String>,
    max_w: f32,
    full_fits: bool,
    measure: &mut impl FnMut(&str) -> f32,
) -> (String, Vec<KeptSpan>) {
    let n = gs.len();
    if n <= 1 || max_w <= 0. {
        return (ELLIPSIS.to_string(), Vec::new());
    }
    let diff = differing_span(gs, others, cache);
    let mut lo = 1usize;
    let mut hi = if full_fits { n } else { n - 1 };
    let mut best: Option<(String, Vec<KeptSpan>)> = None;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        let (candidate, spans) = label_window_candidate(gs, diff, mid);
        if measure(&candidate) <= max_w {
            best = Some((candidate, spans));
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    best.unwrap_or_else(|| (ELLIPSIS.to_string(), Vec::new()))
}

fn active_prefixes<'a>(ns: &'a str, others: &[(&str, &[&str])]) -> Vec<&'a str> {
    let ns_differs = !ns.is_empty() && others.iter().any(|(ons, _)| *ons != ns);
    if ns_differs {
        vec![ns, compact_ns(ns)]
    } else if !ns.is_empty() {
        vec![ns, compact_ns(ns), ""]
    } else {
        vec![""]
    }
}

fn bsearch_prefixed_caption(
    ns: &str,
    others: &[(&str, &[&str])],
    min_k: usize,
    max_k: usize,
    max_w: f32,
    build: impl Fn(&str, usize) -> String,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    for prefix in active_prefixes(ns, others) {
        let min_probe = build(prefix, min_k);
        let min_w = measure(&min_probe);
        if min_w > max_w {
            continue;
        }
        let (mut lo, mut hi) = (min_k + 1, max_k);
        let mut best = (min_probe, min_w);
        while lo <= hi {
            let mid = lo + (hi - lo) / 2;
            let candidate = build(prefix, mid);
            let w = measure(&candidate);
            if w <= max_w {
                best = (candidate, w);
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        return Some(best);
    }
    None
}

/// Pre-segmented caption source passed to single-span and multi-span sibling distinctness fitters.
#[derive(Clone, Copy)]
pub(in super::super) struct CaptionSpec<'a> {
    pub ns: &'a str,
    pub had_lead: bool,
    pub had_trail: bool,
    pub gs: &'a [&'a str],
}

fn caption_diff<'a>(
    spec: CaptionSpec<'a>,
    others: &[(&str, &[&'a str])],
    cache: &mut HashMap<&'a str, String>,
) -> (usize, usize) {
    let same_ns: Vec<&[&'a str]> = others
        .iter()
        .filter_map(|&(ons, ogs)| (ons == spec.ns).then_some(ogs))
        .collect();
    differing_span(spec.gs, &same_ns, cache)
}

/// Builds a measured fitted caption centered on the differing grapheme span against pre-segmented siblings.
pub(in super::super) fn fit_distinct_caption_prepped<'a>(
    spec: CaptionSpec<'a>,
    others: &[(&str, &[&'a str])],
    cache: &mut HashMap<&'a str, String>,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    let (ns, had_lead, had_trail, gs) = (spec.ns, spec.had_lead, spec.had_trail, spec.gs);
    let n = gs.len();
    if n == 0 || max_w <= 0. {
        return None;
    }
    let diff = caption_diff(spec, others, cache);
    bsearch_prefixed_caption(
        ns,
        others,
        1,
        n,
        max_w,
        |prefix, k| {
            let (start, end) = window_slice_bounds(gs, diff, k, had_lead, had_trail);
            let raw = gs[start..end].concat();
            let trimmed = raw.trim();
            let slice = if trimmed.is_empty() {
                raw.as_str()
            } else {
                trimmed
            };
            let lead = if had_lead || start > 0 {
                ELLIPSIS.to_string()
            } else {
                String::new()
            };
            let trail = if had_trail || end < n {
                ELLIPSIS.to_string()
            } else {
                String::new()
            };
            format!("({prefix}{lead}{slice}{trail})")
        },
        measure,
    )
}

fn anchor_window(gs: &[&str], pos: usize, k: usize) -> (usize, usize) {
    let n = gs.len();
    let k = k.clamp(1, n);
    let (tok_s, tok_e) = token_bounds(gs, pos, (pos + 1).min(n));
    let tok_len = tok_e.saturating_sub(tok_s);
    let start = if tok_len <= k {
        tok_s.saturating_sub((k - tok_len) / 2).min(n - k)
    } else {
        pos.saturating_sub(k / 2).min(n - k)
    };
    (start, (start + k).min(n))
}

/// Keeps both the earliest and latest differing spans separated by `U+2026` when one span cannot separate siblings.
pub(in super::super) fn fit_multispan_caption_prepped<'a>(
    spec: CaptionSpec<'a>,
    others: &[(&str, &[&'a str])],
    cache: &mut HashMap<&'a str, String>,
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<(String, f32)> {
    let gs = spec.gs;
    let n = gs.len();
    if n < 2 || max_w <= 0. {
        return None;
    }
    let (first_diff, end_diff) = caption_diff(spec, others, cache);
    let last_diff = end_diff.saturating_sub(1).min(n - 1);
    if first_diff >= last_diff {
        return None;
    }
    bsearch_prefixed_caption(
        spec.ns,
        others,
        2,
        n,
        max_w,
        |prefix, k| {
            let k1 = k.div_ceil(2).max(1);
            let k2 = (k / 2).max(1);
            let (s1, e1) = anchor_window(gs, first_diff, k1);
            let (s2, e2) = anchor_window(gs, last_diff, k2);
            let lead = if spec.had_lead || s1 > 0 {
                ELLIPSIS.to_string()
            } else {
                String::new()
            };
            let trail = if spec.had_trail || e2 < n {
                ELLIPSIS.to_string()
            } else {
                String::new()
            };
            if e1 >= s2 {
                let body = gs[s1..e2].concat();
                format!("({prefix}{lead}{}{trail})", body.trim())
            } else {
                let a = gs[s1..e1].concat();
                let b = gs[s2..e2].concat();
                format!("({prefix}{lead}{}{ELLIPSIS}{}{trail})", a.trim(), b.trim())
            }
        },
        measure,
    )
}
