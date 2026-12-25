//! Custom display names for the seven fixed tag slots (red..gray), keeping on-disk xattr keys immutable (#340).
use super::order::RailSection;
use super::rail::Group;
use super::tags;
use crate::i18n::I18n;
use crate::jsondoc::Json;

pub const SLOTS: [&str; 7] = crate::uischema::TAG_SLOTS;
pub const MAX_NAME_CHARS: usize = crate::uischema::MAX_TAG_NAME_CHARS;

/// Optional sanitized custom display names indexed 0..7 in menu order (Red..Gray).
pub type CustomNames = [Option<String>; 7];

/// Case-insensitive lookup over both canonical names ("Red") and lowercase slot keys ("red").
pub fn index_of_any(name: &str) -> Option<usize> {
    SLOTS
        .iter()
        .position(|slot| slot.eq_ignore_ascii_case(name))
}

/// Fixed slot key ("red".."gray") for any canonical name or slot key.
pub fn slot_of(name: &str) -> Option<&'static str> {
    index_of_any(name).map(|at| SLOTS[at])
}

/// Strip control, BiDi, and invisible characters, trim whitespace, and bound to MAX_NAME_CHARS.
pub fn sanitize_name(raw: &str) -> String {
    crate::uistate::sanitize_tag_label(raw)
}

/// Read sanitized custom tag names from a ui.json document.
pub fn custom_names(state: &Json) -> CustomNames {
    let mut out: CustomNames = Default::default();
    let Some(map) = state.get("tagNames").and_then(Json::as_object) else {
        return out;
    };
    for (slot, value) in map {
        let Some(at) = index_of_any(slot).filter(|&at| SLOTS[at] == slot) else {
            continue;
        };
        let Some(text) = value.as_str() else {
            continue;
        };
        let clean = sanitize_name(text);
        if !clean.is_empty() {
            out[at] = Some(clean);
        }
    }
    out
}

/// Visible label for slot 0..7: custom name if set, otherwise localized default colour name.
pub fn display_slot(catalog: &I18n, custom: &CustomNames, at: usize) -> String {
    if let Some(name) = custom
        .get(at)
        .and_then(Option::as_ref)
        .filter(|s| !s.is_empty())
    {
        return name.clone();
    }
    tags::NAMES
        .get(at)
        .map_or_else(String::new, |name| catalog.tr(tags::label_key(name)))
}

/// Visible label for any stored tag name: custom/localized name for known slots, raw name for foreign tags.
pub fn display_name(catalog: &I18n, custom: &CustomNames, name: &str) -> String {
    match index_of_any(name) {
        Some(at) => display_slot(catalog, custom, at),
        None => name.to_owned(),
    }
}

/// Patch object for one slot; an empty sanitized name clears the custom override back to default.
pub fn patch_slot(slot: &str, raw: &str) -> Json {
    Json::Obj(vec![(
        "tagNames".to_owned(),
        Json::Obj(vec![(slot.to_owned(), Json::Str(sanitize_name(raw)))]),
    )])
}

/// True when a sanitized non-empty name collides case-insensitively with another slot's
/// canonical name, localized default label, or existing custom display name.
pub fn name_conflicts(slot_index: usize, name: &str, custom: &CustomNames, catalog: &I18n) -> bool {
    if name.is_empty() {
        return false;
    }
    if index_of_any(name).is_some_and(|other| other != slot_index) {
        return true;
    }
    let needle = name.to_lowercase();
    for (at, existing) in custom.iter().enumerate() {
        if at != slot_index
            && existing
                .as_deref()
                .is_some_and(|label| label.to_lowercase() == needle)
        {
            return true;
        }
    }
    for (at, canonical) in tags::NAMES.iter().enumerate() {
        if at != slot_index && catalog.tr(tags::label_key(canonical)).to_lowercase() == needle {
            return true;
        }
    }
    false
}

/// Apply custom names onto TAGS rail entries while keeping canonical `entry.tag` immutable.
pub fn apply_to_sections(sections: &mut [RailSection], custom: &CustomNames) {
    for section in sections {
        for row in &mut section.rows {
            if row.group == Group::Tag
                && let Some(tag) = row.tag
                && let Some(at) = index_of_any(tag)
            {
                if let Some(name) = &custom[at] {
                    row.label = name.clone();
                    row.label_key = "";
                } else {
                    row.label.clear();
                    row.label_key = tags::label_key(tag);
                }
            }
        }
    }
}

/// Parsed tag chip for a search strip: the canonical slot index, shown label, and remaining query text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchTagChip {
    pub slot: usize,
    pub label: String,
    pub rest: String,
}

/// Match a tag term to its slot index; canonical slot names always win over custom names.
pub fn match_term(term: &str, custom: &CustomNames, catalog: &I18n) -> Option<usize> {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(at) = index_of_any(trimmed) {
        return Some(at);
    }
    let needle = trimmed.to_lowercase();
    for (at, label) in custom.iter().enumerate() {
        if let Some(custom_name) = label
            && custom_name.to_lowercase() == needle
        {
            return Some(at);
        }
    }
    for (at, name) in tags::NAMES.iter().enumerate() {
        if catalog.tr(tags::label_key(name)).to_lowercase() == needle {
            return Some(at);
        }
    }
    None
}

/// Translate user-entered `tag:<custom>` or `tag:"<custom with spaces>"` terms to canonical `tag:<Name>` for the backend.
pub fn resolve_search_query(query: &str, custom: &CustomNames, catalog: &I18n) -> String {
    let mut out = String::with_capacity(query.len());
    let mut rest = query;
    while !rest.is_empty() {
        let ws_len = rest
            .char_indices()
            .find(|(_, ch)| !ch.is_whitespace())
            .map_or(rest.len(), |(at, _)| at);
        out.push_str(&rest[..ws_len]);
        rest = &rest[ws_len..];
        if rest.is_empty() {
            break;
        }
        let is_tag = rest
            .get(..4)
            .is_some_and(|head| head.eq_ignore_ascii_case("tag:"));
        if is_tag {
            let after = &rest[4..];
            if let Some(quoted) = after.strip_prefix('"')
                && let Some(end) = quoted.find('"')
            {
                let term = &quoted[..end];
                if let Some(at) = match_term(term, custom, catalog) {
                    out.push_str("tag:");
                    out.push_str(tags::NAMES[at]);
                } else {
                    out.push_str(&rest[..4 + 1 + end + 1]);
                }
                rest = &quoted[end + 1..];
                continue;
            }
            let token_len = rest
                .char_indices()
                .find(|(_, ch)| ch.is_whitespace())
                .map_or(rest.len(), |(at, _)| at);
            let token = &rest[..token_len];
            let term = &token[4..];
            if index_of_any(term).is_some() {
                out.push_str(token);
            } else if let Some(at) = match_term(term, custom, catalog) {
                out.push_str("tag:");
                out.push_str(tags::NAMES[at]);
            } else {
                out.push_str(token);
            }
            rest = &rest[token_len..];
        } else {
            let token_len = rest
                .char_indices()
                .find(|(_, ch)| ch.is_whitespace())
                .map_or(rest.len(), |(at, _)| at);
            out.push_str(&rest[..token_len]);
            rest = &rest[token_len..];
        }
    }
    out
}

/// Extract a leading known tag term from a search query so the search strip can paint a tag chip.
pub fn search_tag_chip(query: &str, custom: &CustomNames, catalog: &I18n) -> Option<SearchTagChip> {
    let trimmed = query.trim_start();
    let after = trimmed
        .get(..4)
        .filter(|head| head.eq_ignore_ascii_case("tag:"))
        .map(|_| &trimmed[4..])?;
    let (term, tail) = if let Some(quoted) = after.strip_prefix('"') {
        let end = quoted.find('"')?;
        (&quoted[..end], quoted[end + 1..].trim_start())
    } else {
        let end = after
            .char_indices()
            .find(|(_, ch)| ch.is_whitespace())
            .map_or(after.len(), |(at, _)| at);
        (&after[..end], after[end..].trim_start())
    };
    let slot = match_term(term, custom, catalog)?;
    Some(SearchTagChip {
        slot,
        label: display_slot(catalog, custom, slot),
        rest: tail.to_owned(),
    })
}
