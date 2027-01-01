//! Collision-proof, width-bounded duplicate drive-name disambiguators for Settings > Places.
use crate::ui_logic_device_rail::hidden::HiddenDevice;
use std::collections::{HashMap, HashSet};
use unicode_normalization::UnicodeNormalization;

pub const ELLIPSIS: char = '\u{2026}';
const MAX_DISAMBIG_BODY: usize = 16;

fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'..='\u{1160}'
            | '\u{17B4}'..='\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{200B}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0000}'..='\u{E0FFF}'
    )
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Returns true when stripping invisible format marks, shaping joiners, and whitespace leaves no visible text.
pub fn is_visually_blank(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_whitespace() || is_invisible_format(c) || is_joiner(c))
}

/// Visual comparison fold without boundary trimming (keeps single space graphemes such as U+00A0 as `" "`).
pub fn canonical_fold_untrimmed(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|&c| !is_invisible_format(c))
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    cleaned
        .nfc()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// Whole-name visual comparison key: strips default-ignorable format marks, maps Unicode
/// whitespace to ASCII space, trims boundary ASCII spaces and joiners, and applies idempotent
/// NFC + lowercase + NFC folding while preserving interior shaping joiners.
pub fn canonical_fold(s: &str) -> String {
    canonical_fold_untrimmed(s)
        .trim_matches(|c| c == ' ' || is_joiner(c))
        .to_owned()
}

fn split_hidden_id(id: &str) -> (&str, &str) {
    for prefix in ["partuuid:", "uuid:", "device:"] {
        if let Some(rest) = id.strip_prefix(prefix) {
            return (prefix, rest);
        }
    }
    ("", id)
}

fn bounded_tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let tail: String = chars[chars.len() - keep..].iter().collect();
    format!("{ELLIPSIS}{tail}")
}

fn bounded_head(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(1);
    let head: String = chars[..keep].iter().collect();
    format!("{head}{ELLIPSIS}")
}

fn short_id_tag(id: &str, head: bool, include_ns: bool) -> String {
    let (ns, rest) = split_hidden_id(id);
    let prefix = if include_ns { ns } else { "" };
    if matches!(ns, "partuuid:" | "uuid:") {
        let compact: String = rest
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let body = if compact.is_empty() {
            bounded_tail(rest, 8)
        } else if compact.len() <= 8 {
            compact
        } else if head {
            compact[..8].to_owned()
        } else {
            compact[compact.len() - 8..].to_owned()
        };
        return format!("{prefix}{body}");
    }
    let budget = if include_ns {
        MAX_DISAMBIG_BODY.saturating_sub(prefix.len()).max(6)
    } else {
        MAX_DISAMBIG_BODY
    };
    if ns == "device:" || rest.contains('/') {
        let base = rest.rsplit('/').find(|seg| !seg.is_empty()).unwrap_or(rest);
        let body = if head {
            bounded_head(rest, budget)
        } else {
            bounded_tail(base, budget)
        };
        return format!("{prefix}{body}");
    }
    let body = if head {
        bounded_head(rest, budget.min(8))
    } else {
        bounded_tail(rest, budget.min(8))
    };
    format!("{prefix}{body}")
}

fn differing_window_tag(id: &str, others: &[&str]) -> String {
    let (ns, rest) = split_hidden_id(id);
    let chars: Vec<char> = rest.chars().collect();
    let mut best_diff = None;
    for &other in others {
        if other == id {
            continue;
        }
        let (other_ns, other_rest) = split_hidden_id(other);
        if other_ns != ns {
            continue;
        }
        let mut other_len = 0usize;
        let mut diff = None;
        for (idx, other_ch) in other_rest.chars().enumerate() {
            other_len = idx + 1;
            match chars.get(idx) {
                Some(ch) if ch.eq_ignore_ascii_case(&other_ch) => {}
                _ => {
                    diff = Some(idx);
                    break;
                }
            }
        }
        let pos = diff.unwrap_or_else(|| chars.len().min(other_len));
        best_diff = Some(best_diff.map_or(pos, |cur: usize| cur.max(pos)));
    }
    let budget = MAX_DISAMBIG_BODY.saturating_sub(ns.len()).max(6);
    let Some(diff_at) = best_diff else {
        return short_id_tag(id, false, true);
    };
    if chars.len() <= budget {
        return format!("{ns}{rest}");
    }
    let room = budget.saturating_sub(1);
    let start = diff_at.saturating_sub(room / 2).min(chars.len() - room);
    let end = (start + room).min(chars.len());
    let slice: String = chars[start..end].iter().collect();
    if start > 0 {
        format!("{ns}{ELLIPSIS}{slice}")
    } else {
        format!("{ns}{slice}{ELLIPSIS}")
    }
}

fn fnv1a_tag(id: &str) -> String {
    let (ns, _) = split_hidden_id(id);
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in id.as_bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{ns}#{hash:08x}")
}

fn all_distinct(tags: &[String]) -> bool {
    let mut seen = HashSet::with_capacity(tags.len());
    tags.iter()
        .all(|tag| !tag.is_empty() && seen.insert(canonical_fold(tag)))
}

fn pick_distinct_tags(group_ids: &[&str]) -> Vec<String> {
    for (head, include_ns) in [(false, false), (true, false), (false, true), (true, true)] {
        let tags: Vec<String> = group_ids
            .iter()
            .map(|id| short_id_tag(id, head, include_ns))
            .collect();
        if all_distinct(&tags) {
            return tags;
        }
    }
    let window_tags: Vec<String> = group_ids
        .iter()
        .map(|id| differing_window_tag(id, group_ids))
        .collect();
    if all_distinct(&window_tags) {
        return window_tags;
    }
    let hash_tags: Vec<String> = group_ids.iter().map(|id| fnv1a_tag(id)).collect();
    if all_distinct(&hash_tags) {
        return hash_tags;
    }
    group_ids
        .iter()
        .enumerate()
        .map(|(n, id)| format!("{}#{}", short_id_tag(id, false, true), n + 1))
        .collect()
}

/// Assigns a bounded, strictly unique disambiguator to every hidden drive sharing a display name.
pub(super) fn hidden_device_disambiguators(
    entries: &[HiddenDevice],
    labels: &[String],
) -> Vec<Option<String>> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for label in labels {
        *counts.entry(canonical_fold(label)).or_insert(0) += 1;
    }
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (idx, label) in labels.iter().enumerate() {
        let key = canonical_fold(label);
        if counts.get(&key).copied().unwrap_or(0) > 1 {
            groups.entry(key).or_default().push(idx);
        }
    }
    let mut out = vec![None; entries.len()];
    for indices in groups.values() {
        let group_ids: Vec<&str> = indices.iter().map(|&i| entries[i].id.as_str()).collect();
        let chosen = pick_distinct_tags(&group_ids);
        for (&idx, tag) in indices.iter().zip(chosen) {
            out[idx] = Some(tag);
        }
    }
    out
}
