// Merge saved state and caller patches onto defaults and migrate 0.1.3's view.json.
use crate::jsondoc::{self, Json};
use crate::uischema::{
    defaults, Rule, MAX_FOLDER_SORTS, MAX_FOLDER_VIEWS, OPTIONAL_COLUMNS, SCHEMA, SIDEBAR_STOPS,
    TAG_SLOTS,
};

#[path = "uistate_rules.rs"]
mod rules;

use rules::{
    check, clean_folder_sorts, clean_folder_views, clean_hidden_devices, clean_tag_names, fits,
    merge_hidden_devices, sanitize_tag_name, tag_name_collides_canonical,
};
#[allow(
    unused_imports,
    reason = "this shared module also builds inside the launcher"
)]
pub use rules::{
    column_order, is_a_place, normalize_hidden_id, sanitize_tag_name as sanitize_tag_label,
    valid_hidden_id,
};

// Never fails: a file this cannot read is a file whose every key falls back to the shipped default.
#[allow(
    dead_code,
    reason = "this shared module also builds inside the launcher"
)]
pub fn from_file(text: &str) -> Json {
    jsondoc::parse(text).map_or_else(|_| defaults(), |found| from_document(&found))
}

pub(crate) fn from_document(found: &Json) -> Json {
    crate::uimigrate::migrated(found, merge(&defaults(), found, SCHEMA))
}

// 0.1.3's $XDG_CONFIG_HOME/flea/view.json. hiddenCols named what was hidden, so this inverts it;
// uiScale is dropped deliberately, because the new design stores an Omarchy stop only.
pub fn from_view_json(text: &str) -> Json {
    let mut out = defaults();
    let hidden: Vec<String> = match jsondoc::parse(text)
        .ok()
        .as_ref()
        .and_then(|v| v.get("hiddenCols"))
        .and_then(Json::as_array)
    {
        Some(items) => items
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_string)
            .collect(),
        None => return out,
    };
    let mut shown = vec![Json::Str("name".to_string())];
    for key in OPTIONAL_COLUMNS {
        if !hidden.iter().any(|h| h == key) {
            shown.push(Json::Str(key.to_string()));
        }
    }
    if let Json::Obj(pairs) = &mut out {
        for pair in pairs.iter_mut() {
            if pair.0 == "columns" {
                pair.1 = Json::Arr(shown);
                break;
            }
        }
    }
    out
}

// The caller-key merge. The whole patch is checked before any of it lands, so a caller that sends
// one bad key changes nothing rather than half of what it asked for.
pub fn patched(current: &Json, patch: &Json) -> Result<Json, String> {
    let pairs = patch
        .as_object()
        .ok_or_else(|| "a ui.json patch must be a JSON object".to_string())?;
    check(pairs, SCHEMA, "")?;
    // Onto the full shape, never onto whatever the caller happened to hold: a nested patch merges
    // into the object beside it, and an absent one would take the patch's half as the whole key.
    let base = merge(&defaults(), current, SCHEMA);
    if let Some(tag_patch) = patch.get("tagNames") {
        check_tag_names_collisions(base.get("tagNames"), tag_patch)?;
    }
    Ok(apply(&base, patch, SCHEMA))
}

fn apply(current: &Json, patch: &Json, schema: &[(&str, Rule)]) -> Json {
    let mut out: Vec<(String, Json)> = current
        .as_object()
        .map(<[(String, Json)]>::to_vec)
        .unwrap_or_default();
    for (key, value) in patch.as_object().unwrap_or(&[]) {
        let rule = schema.iter().find(|(name, _)| name == key).map(|(_, r)| r);
        let group = rule.and_then(|r| match r {
            Rule::Group(sub) => Some(*sub),
            _ => None,
        });
        let held = out.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
        let next = match (group, held, rule) {
            (Some(sub), Some(existing), _) => apply(&existing, value, sub),
            // A map patch merges per entry, so one window's write keeps what another wrote since its read.
            (None, held, Some(Rule::FolderSorts)) => merge_folder_sorts(held, value),
            (None, held, Some(Rule::FolderViews)) => merge_folder_views(held, value),
            (None, held, Some(Rule::ColumnWidths)) => merge_column_widths(held, value),
            (None, held, Some(Rule::TagNames)) => merge_tag_names(held, value),
            (None, held, Some(Rule::HiddenDevices)) => merge_hidden_devices(held, value),
            (None, held, Some(Rule::Plugins)) => crate::uiplugins::merged(held, value),
            _ => normalized(rule, value),
        };
        match out.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = next,
            None => out.push((key.clone(), next)),
        }
    }
    Json::Obj(out)
}

// Known keys first in the shipped order, then whatever a newer Flea left behind, kept as it was read.
fn merge(default: &Json, found: &Json, schema: &[(&str, Rule)]) -> Json {
    let found_pairs = match found.as_object() {
        Some(pairs) => pairs,
        None => return default.clone(),
    };
    let mut out: Vec<(String, Json)> = Vec::new();
    for (key, rule) in schema {
        let fallback = default.get(key).cloned().unwrap_or(Json::Null);
        let kept = match found.get(key) {
            None => fallback,
            Some(value) => match rule {
                Rule::Group(sub) => merge(&fallback, value, sub),
                // A hand-edited map heals one bad entry rather than losing the key.
                Rule::FolderSorts => normalized(Some(rule), &clean_folder_sorts(value)),
                Rule::FolderViews => normalized(Some(rule), &clean_folder_views(value)),
                Rule::HiddenDevices => clean_hidden_devices(value),
                Rule::TagNames => clean_tag_names(value),
                Rule::Plugins => crate::uiplugins::clean(value),
                Rule::ColumnOrder => normalized(Some(rule), value),
                _ if fits(rule, value) => normalized(Some(rule), value),
                _ => fallback,
            },
        };
        out.push(((*key).to_string(), kept));
    }
    for (key, value) in found_pairs {
        if !schema.iter().any(|(k, _)| k == key) {
            out.push((key.clone(), value.clone()));
        }
    }
    Json::Obj(out)
}

// A folder patch names only what changed: each path is forgotten, then re-pushed newest.
fn merge_folder_sorts(held: Option<Json>, patch: &Json) -> Json {
    let mut pairs: Vec<(String, Json)> = held
        .as_ref()
        .and_then(Json::as_object)
        .map(<[(String, Json)]>::to_vec)
        .unwrap_or_default();
    if let Some(entries) = patch.as_object() {
        for (path, order) in entries {
            pairs.retain(|(k, _)| k != path);
            if !matches!(order, Json::Null) {
                pairs.push((path.clone(), order.clone()));
            }
        }
    }
    normalized(Some(&Rule::FolderSorts), &Json::Obj(pairs))
}

// A folder-view patch names only what changed: each path is forgotten, then re-pushed newest.
fn merge_folder_views(held: Option<Json>, patch: &Json) -> Json {
    let mut pairs: Vec<(String, Json)> = held
        .as_ref()
        .and_then(Json::as_object)
        .map(<[(String, Json)]>::to_vec)
        .unwrap_or_default();
    if let Some(entries) = patch.as_object() {
        for (path, view) in entries {
            pairs.retain(|(k, _)| k != path);
            if !matches!(view, Json::Null) {
                pairs.push((path.clone(), view.clone()));
            }
        }
    }
    normalized(Some(&Rule::FolderViews), &Json::Obj(pairs))
}

fn check_tag_names_collisions(held: Option<&Json>, patch: &Json) -> Result<(), String> {
    let merged = merge_tag_names(held.cloned(), patch);
    let mut seen: Vec<String> = Vec::new();
    for (slot, val) in merged.as_object().unwrap_or(&[]) {
        let Some(name) = val.as_str() else { continue };
        if tag_name_collides_canonical(slot, name) {
            return Err(format!(
                "tagNames.{slot} cannot match another tag's colour name"
            ));
        }
        let lower = name.to_lowercase();
        if seen.iter().any(|existing| existing == &lower) {
            return Err(format!("tagNames.{slot} duplicates another tag name"));
        }
        seen.push(lower);
    }
    Ok(())
}

// A tagNames patch updates only the slots it names; empty or null resets a slot to its default name.
fn merge_tag_names(held: Option<Json>, patch: &Json) -> Json {
    let mut pairs: Vec<(String, Json)> = held
        .as_ref()
        .and_then(Json::as_object)
        .map(<[(String, Json)]>::to_vec)
        .unwrap_or_default();
    if let Some(entries) = patch.as_object() {
        for (slot, label) in entries {
            pairs.retain(|(k, _)| k != slot);
            if let Some(clean) = label
                .as_str()
                .map(sanitize_tag_name)
                .filter(|s| !s.is_empty())
            {
                pairs.push((slot.clone(), Json::Str(clean)));
            }
        }
    }
    let mut ordered = Vec::new();
    for slot in TAG_SLOTS {
        if let Some((_, val)) = pairs.iter().rev().find(|(k, _)| k == slot) {
            ordered.push((slot.to_owned(), val.clone()));
        }
    }
    Json::Obj(ordered)
}

// A widths patch replaces only the edges it names, leaving every other edge standing.
fn merge_column_widths(held: Option<Json>, patch: &Json) -> Json {
    let mut pairs: Vec<(String, Json)> = held
        .as_ref()
        .and_then(Json::as_object)
        .map(<[(String, Json)]>::to_vec)
        .unwrap_or_default();
    if let Some(entries) = patch.as_object() {
        for (key, width) in entries {
            pairs.retain(|(k, _)| k != key);
            pairs.push((key.clone(), width.clone()));
        }
    }
    Json::Obj(pairs)
}

fn normalized(rule: Option<&Rule>, value: &Json) -> Json {
    if matches!(rule, Some(Rule::HiddenDevices)) {
        return clean_hidden_devices(value);
    }
    if matches!(rule, Some(Rule::ColumnOrder)) {
        let order = column_order(Some(value));
        return Json::Arr(order.map(|key| Json::Str(key.to_string())).to_vec());
    }
    if matches!(rule, Some(Rule::SidebarWidth)) {
        let requested = value.as_f64().unwrap_or(192.0);
        let mut nearest = SIDEBAR_STOPS[0];
        for stop in SIDEBAR_STOPS {
            if (stop - requested).abs() < (nearest - requested).abs() {
                nearest = stop;
            }
        }
        return Json::Num(format!("{}", nearest));
    }
    // The maps are oldest first, so a write past their cap drops the longest-ago entry.
    if matches!(rule, Some(Rule::FolderSorts) | Some(Rule::FolderViews)) {
        if let Json::Obj(pairs) = value {
            let cap = if matches!(rule, Some(Rule::FolderViews)) {
                MAX_FOLDER_VIEWS
            } else {
                MAX_FOLDER_SORTS
            };
            if pairs.len() > cap {
                return Json::Obj(pairs[pairs.len() - cap..].to_vec());
            }
        }
        return value.clone();
    }
    value.clone()
}

#[cfg(test)]
#[path = "uistate_tests.rs"]
mod tests;
