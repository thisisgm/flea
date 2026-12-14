// Merge saved state and caller patches onto defaults and migrate 0.1.3's view.json.
use crate::jsondoc::{self, Json};
use crate::uischema::{
    defaults, Rule, COLUMN_KEYS, COLUMN_WIDTH_KEYS, COLUMN_WIDTH_MAX, COLUMN_WIDTH_MIN,
    MAX_FOLDER_SORTS, MAX_FOLDER_VIEWS, MAX_LAST_TABS, OPTIONAL_COLUMNS, SCHEMA, SIDEBAR_STOPS,
    SORT_KEYS, TEXT_SIZE_STOPS,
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
    Ok(apply(&merge(&defaults(), current, SCHEMA), patch, SCHEMA))
}

fn check(pairs: &[(String, Json)], schema: &[(&str, Rule)], prefix: &str) -> Result<(), String> {
    for (key, value) in pairs {
        let rule = schema
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, r)| r)
            .ok_or_else(|| format!("{}{} is not a ui.json key", prefix, key))?;
        match rule {
            Rule::Group(sub) => {
                let inner = value.as_object().ok_or_else(|| {
                    format!("{}{} takes an object, not {}", prefix, key, one_line(value))
                })?;
                check(inner, sub, &format!("{}{}.", prefix, key))?;
            }
            // A front end that could write the stamp could rewind a migration the file has already had.
            Rule::Version => {
                return Err(format!(
                    "{}{} is kept by Flea and no patch sets it",
                    prefix, key
                ))
            }
            // A null folderSorts entry forgets that path, and only a patch may send one.
            Rule::FolderSorts if is_folder_sorts_patch(value) => {}
            // A null folderViews entry forgets that path, and only a patch may send one.
            Rule::FolderViews if is_folder_views_patch(value) => {}
            Rule::Plugins if crate::uiplugins::is_patch(value) => {}
            _ if fits(rule, value) => {}
            _ => {
                return Err(format!(
                    "{}{} does not take {}",
                    prefix,
                    key,
                    one_line(value)
                ))
            }
        }
    }
    Ok(())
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
                Rule::Plugins => crate::uiplugins::clean(value),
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

fn fits(rule: &Rule, value: &Json) -> bool {
    match rule {
        Rule::Bool => value.as_bool().is_some(),
        Rule::Word(words) => value.as_str().map(|s| words.contains(&s)).unwrap_or(false),
        Rule::Columns => is_column_set(value),
        Rule::Favourites => value.as_array().is_some(),
        Rule::SidebarWidth => value.as_f64().is_some_and(f64::is_finite),
        // Handoff 5a stores the two panes or nothing, so a third path is a shape no restore can read.
        Rule::Pair => match value.as_array() {
            Some(items) => {
                (items.is_empty() || items.len() == 2) && every_string(value, is_a_place)
            }
            None => false,
        },
        // An absolute path or a uri, or "" for one nothing has chosen or recorded. Nothing else:
        // a relative path in ui.json would be resolved against whatever directory Flea was started in.
        Rule::Place => match value.as_str() {
            Some(text) => text.is_empty() || is_a_place(text),
            None => false,
        },
        Rule::Ids => every_string(value, is_action_id),
        // The whole remembered strip stands or falls together, like lastPath does.
        Rule::LastTabs => is_last_tabs(value),
        Rule::FolderSorts => is_folder_sorts(value),
        Rule::FolderViews => is_folder_views(value),
        Rule::ColumnWidths => is_column_widths(value),
        Rule::Tracks => value.as_array().is_some_and(|items| {
            items.len() <= 4
                && items
                    .iter()
                    .all(|item| fits(&Rule::Count(1.0, 10000.0), item))
        }),
        Rule::Plugins => crate::uiplugins::fits(value),
        Rule::Count(low, high) => match value.as_f64() {
            Some(n) => n.fract() == 0.0 && n >= *low && n <= *high,
            None => false,
        },
        Rule::Version => fits(&Rule::Count(0.0, f64::MAX), value),
        Rule::TextSize => match value {
            Json::Str(s) => s == "system",
            _ => value
                .as_f64()
                .map(|n| TEXT_SIZE_STOPS.contains(&n))
                .unwrap_or(false),
        },
        Rule::Group(_) => value.as_object().is_some(),
    }
}

fn every_string(value: &Json, ok: impl Fn(&str) -> bool) -> bool {
    match value.as_array() {
        Some(items) => items
            .iter()
            .all(|item| item.as_str().map(&ok).unwrap_or(false)),
        None => false,
    }
}

// The list row's own set. uischema's columns row says name is never optional and ui/js/Columns.js
// draws it whatever this holds, so every entry is a column key, each of them once, and name is one.
fn is_column_set(value: &Json) -> bool {
    let items = match value.as_array() {
        Some(items) => items,
        None => return false,
    };
    let mut seen: Vec<&str> = Vec::new();
    for item in items {
        match item.as_str() {
            Some(key) if COLUMN_KEYS.contains(&key) && !seen.contains(&key) => seen.push(key),
            _ => return false,
        }
    }
    seen.contains(&"name")
}

// An action id is one of keys.toml's own, and 32 of its 48 are camelCase, so this is the shape of
// an identifier rather than a case: ASCII letters, digits, hyphen and underscore, and nothing else.
fn is_action_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// A remembered pane is somewhere the restore can list: an absolute path, or a URI naming its root.
fn is_a_place(s: &str) -> bool {
    s.starts_with('/') || s.contains("://")
}

// Every open tab's folder in order, with the current tab's index inside the list.
// Sample input: {"paths": ["/a", "/b"], "index": 1}.
fn is_last_tabs(value: &Json) -> bool {
    let pairs = match value.as_object() {
        Some(pairs) => pairs,
        None => return false,
    };
    if pairs.len() != 2 {
        return false;
    }
    let paths = match value.get("paths") {
        Some(Json::Arr(items)) => items,
        _ => return false,
    };
    if paths.len() > MAX_LAST_TABS
        || !paths
            .iter()
            .all(|p| p.as_str().map(is_a_place).unwrap_or(false))
    {
        return false;
    }
    match value.get("index").and_then(Json::as_f64) {
        Some(n) if n.fract() == 0.0 && n >= 0.0 => {
            let at = n as usize;
            if paths.is_empty() {
                at == 0
            } else {
                at < paths.len()
            }
        }
        _ => false,
    }
}

// ListColumns040's remembered widths: each entry a resizable column key to whole pixels.
// Sample input: {"size": 120, "date": 140}.
fn is_column_widths(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs.iter().all(|(key, width)| {
            COLUMN_WIDTH_KEYS.contains(&key.as_str())
                && width.as_f64().is_some_and(|n| {
                    n.is_finite()
                        && n.fract() == 0.0
                        && (COLUMN_WIDTH_MIN..=COLUMN_WIDTH_MAX).contains(&n)
                })
        }),
        None => false,
    }
}

// A patch names only what changed, so a null folderSorts entry forgets that path.
fn is_folder_sorts_patch(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs.iter().all(|(path, order)| {
            is_a_place(path) && (matches!(order, Json::Null) || is_sort_order(order))
        }),
        None => false,
    }
}

// The per-folder sort map: each key a place, each value a sort order in sort's own shape.
// Sample input: {"/home/gm/Work": {"key": "size", "reverse": true}}.
fn is_folder_sorts(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs
            .iter()
            .all(|(path, order)| is_a_place(path) && is_sort_order(order)),
        None => false,
    }
}

// A read keeps the entries a hand edit left valid and drops only the bad ones.
// Sample input: {"/home/gm/Work": {"key": "size", "reverse": true}}.
fn clean_folder_sorts(value: &Json) -> Json {
    match value.as_object() {
        Some(pairs) => Json::Obj(
            pairs
                .iter()
                .filter(|(path, order)| is_a_place(path) && is_sort_order(order))
                .map(|(path, order)| (path.clone(), order.clone()))
                .collect(),
        ),
        None => Json::Obj(Vec::new()),
    }
}

// A patch may forget one path with null; a stored value is one of the three browser views.
fn is_folder_views_patch(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs.iter().all(|(path, view)| {
            is_a_place(path) && (matches!(view, Json::Null) || is_folder_view(view))
        }),
        None => false,
    }
}

// The per-folder view map: each path holds a browser view, never the dual-pane window layout.
fn is_folder_views(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs
            .iter()
            .all(|(path, view)| is_a_place(path) && is_folder_view(view)),
        None => false,
    }
}

fn clean_folder_views(value: &Json) -> Json {
    match value.as_object() {
        Some(pairs) => Json::Obj(
            pairs
                .iter()
                .filter(|(path, view)| is_a_place(path) && is_folder_view(view))
                .map(|(path, view)| (path.clone(), view.clone()))
                .collect(),
        ),
        None => Json::Obj(Vec::new()),
    }
}

fn is_folder_view(value: &Json) -> bool {
    value
        .as_str()
        .is_some_and(|view| ["list", "columns", "grid"].contains(&view))
}

// Sample input: {"key": "size", "reverse": true}.
fn is_sort_order(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => {
            pairs.len() == 2
                && pairs
                    .iter()
                    .any(|(k, v)| k == "key" && v.as_str().is_some_and(|s| SORT_KEYS.contains(&s)))
                && pairs
                    .iter()
                    .any(|(k, v)| k == "reverse" && v.as_bool().is_some())
        }
        None => false,
    }
}

// One elided line for an error sentence, never the whole pretty document. Counted in characters,
// because a value here can be any string a user typed and a byte cut lands inside one.
const ELIDE_AT: usize = 40;
fn one_line(value: &Json) -> String {
    let rendered = jsondoc::render(value);
    let flat: String = rendered.split_whitespace().collect::<Vec<&str>>().join(" ");
    if flat.chars().count() > ELIDE_AT {
        return format!("{}...", flat.chars().take(ELIDE_AT).collect::<String>());
    }
    flat
}

#[cfg(test)]
#[path = "uistate_tests.rs"]
mod tests;
