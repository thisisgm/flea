//! Tag display-name validation, sanitization, and healing rules for ui.json (#340).
use crate::jsondoc::Json;
use crate::uischema::{MAX_TAG_NAME_CHARS, TAG_SLOTS};

pub fn is_forbidden_tag_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{061C}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

pub fn sanitize_tag_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !is_forbidden_tag_char(*ch))
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= MAX_TAG_NAME_CHARS {
        return trimmed.to_owned();
    }
    trimmed
        .chars()
        .take(MAX_TAG_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

pub(crate) fn tag_name_collides_canonical(slot: &str, name: &str) -> bool {
    TAG_SLOTS
        .iter()
        .any(|other| *other != slot && other.eq_ignore_ascii_case(name))
}

pub(crate) fn is_tag_names_patch(value: &Json) -> bool {
    value.as_object().is_some_and(|pairs| {
        pairs.iter().all(|(slot, label)| {
            TAG_SLOTS.contains(&slot.as_str())
                && match label {
                    Json::Null => true,
                    Json::Str(text) => {
                        !text.chars().any(is_forbidden_tag_char)
                            && text.trim().chars().count() <= MAX_TAG_NAME_CHARS
                    }
                    _ => false,
                }
        })
    })
}

pub(crate) fn is_tag_names(value: &Json) -> bool {
    let Some(pairs) = value.as_object() else {
        return false;
    };
    let mut seen: Vec<String> = Vec::new();
    for (slot, label) in pairs {
        if !TAG_SLOTS.contains(&slot.as_str()) {
            return false;
        }
        let Some(text) = label.as_str() else {
            return false;
        };
        if text.is_empty()
            || text != text.trim()
            || text.chars().any(is_forbidden_tag_char)
            || text.chars().count() > MAX_TAG_NAME_CHARS
            || tag_name_collides_canonical(slot, text)
        {
            return false;
        }
        let lower = text.to_lowercase();
        if seen.iter().any(|existing| existing == &lower) {
            return false;
        }
        seen.push(lower);
    }
    true
}

pub(crate) fn clean_tag_names(value: &Json) -> Json {
    let Some(pairs) = value.as_object() else {
        return Json::Obj(Vec::new());
    };
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for slot in TAG_SLOTS {
        let found = pairs
            .iter()
            .rev()
            .find(|(key, _)| key == slot)
            .and_then(|(_, val)| val.as_str())
            .map(sanitize_tag_name)
            .filter(|name| !name.is_empty() && !tag_name_collides_canonical(slot, name));
        if let Some(name) = found {
            let lower = name.to_lowercase();
            if !seen.iter().any(|existing| existing == &lower) {
                seen.push(lower);
                out.push((slot.to_owned(), Json::Str(name)));
            }
        }
    }
    Json::Obj(out)
}
