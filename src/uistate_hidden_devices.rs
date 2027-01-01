//! Validation, normalization, delta merging, and healing rules for ui.json `places.hiddenDevices`.
use crate::jsondoc::Json;

pub const MAX_HIDDEN_DEVICES: usize = 64;
pub const MAX_HIDDEN_ID_BYTES: usize = 256;
pub const MAX_HIDDEN_LABEL_BYTES: usize = 128;

fn valid_text(text: &str, max_bytes: usize) -> bool {
    text.len() <= max_bytes && !text.chars().any(char::is_control)
}

pub fn valid_hidden_id(id: &str) -> bool {
    if id.trim().is_empty() || !valid_text(id, MAX_HIDDEN_ID_BYTES) {
        return false;
    }
    if let Some(rest) = id.strip_prefix("partuuid:") {
        return !rest.trim().is_empty();
    }
    if let Some(rest) = id.strip_prefix("uuid:") {
        return !rest.trim().is_empty();
    }
    if let Some(rest) = id.strip_prefix("device:") {
        return !rest.trim().is_empty();
    }
    true
}

pub fn normalize_hidden_id(id: &str) -> String {
    if let Some(rest) = id.strip_prefix("partuuid:") {
        return format!("partuuid:{}", rest.to_ascii_lowercase());
    }
    if let Some(rest) = id.strip_prefix("uuid:") {
        return format!("uuid:{}", rest.to_ascii_lowercase());
    }
    id.to_owned()
}

fn valid_entry(value: &Json) -> Option<(&str, &str)> {
    let pairs = value.as_object()?;
    if pairs.len() != 2 {
        return None;
    }
    let id = value
        .get("id")
        .and_then(Json::as_str)
        .filter(|s| valid_hidden_id(s))?;
    let label = value
        .get("label")
        .and_then(Json::as_str)
        .filter(|s| valid_text(s, MAX_HIDDEN_LABEL_BYTES))?;
    Some((id, label))
}

/// Caller array patches must send up to 64 valid `{id, label}` objects.
pub(crate) fn is_hidden_devices(value: &Json) -> bool {
    let Some(items) = value.as_array() else {
        return false;
    };
    items.len() <= MAX_HIDDEN_DEVICES && items.iter().all(|item| valid_entry(item).is_some())
}

/// Caller delta patches map each valid hidden id to a valid label (add) or null (remove).
pub(crate) fn is_hidden_devices_patch(value: &Json) -> bool {
    let Some(pairs) = value.as_object() else {
        return false;
    };
    pairs.len() <= MAX_HIDDEN_DEVICES
        && pairs.iter().all(|(id, entry)| {
            valid_hidden_id(id)
                && (matches!(entry, Json::Null)
                    || entry
                        .as_str()
                        .is_some_and(|label| valid_text(label, MAX_HIDDEN_LABEL_BYTES)))
        })
}

fn collect_clean(value: &Json) -> Vec<(String, String)> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for item in items {
        if out.len() >= MAX_HIDDEN_DEVICES {
            break;
        }
        let Some(id) = item
            .get("id")
            .and_then(Json::as_str)
            .filter(|s| valid_hidden_id(s))
        else {
            continue;
        };
        let Some(label) = item
            .get("label")
            .and_then(Json::as_str)
            .filter(|s| valid_text(s, MAX_HIDDEN_LABEL_BYTES))
        else {
            continue;
        };
        let normalized = normalize_hidden_id(id);
        if out.iter().any(|(existing, _)| existing == &normalized) {
            continue;
        }
        out.push((normalized, label.to_owned()));
    }
    out
}

fn render_entries(entries: Vec<(String, String)>) -> Json {
    Json::Arr(
        entries
            .into_iter()
            .take(MAX_HIDDEN_DEVICES)
            .map(|(id, label)| {
                Json::Obj(vec![
                    ("id".into(), Json::Str(id)),
                    ("label".into(), Json::Str(label)),
                ])
            })
            .collect(),
    )
}

/// Saved files heal safely: malformed records drop, normalized ids deduplicate in order, and the list caps at 64.
pub(crate) fn clean_hidden_devices(value: &Json) -> Json {
    render_entries(collect_clean(value))
}

/// Merges either a full replacement array or a per-id delta object onto the current saved array.
pub(crate) fn merge_hidden_devices(held: Option<Json>, patch: &Json) -> Json {
    if patch.as_array().is_some() {
        return clean_hidden_devices(patch);
    }
    let mut list = held.as_ref().map(collect_clean).unwrap_or_default();
    if let Some(entries) = patch.as_object() {
        for (raw_id, val) in entries {
            if !valid_hidden_id(raw_id) {
                continue;
            }
            let id = normalize_hidden_id(raw_id);
            if matches!(val, Json::Null) {
                list.retain(|(existing, _)| existing != &id);
            } else if let Some(label) = val
                .as_str()
                .filter(|label| valid_text(label, MAX_HIDDEN_LABEL_BYTES))
                && !list.iter().any(|(existing, _)| existing == &id)
                && list.len() < MAX_HIDDEN_DEVICES
            {
                list.push((id, label.to_owned()));
            }
        }
    }
    render_entries(list)
}
