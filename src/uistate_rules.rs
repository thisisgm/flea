// Validate saved values and caller patches against the ui.json schema.
use crate::jsondoc::{self, Json};
use crate::uischema::{
    Rule, COLUMN_KEYS, COLUMN_ORDER, COLUMN_WIDTH_KEYS, COLUMN_WIDTH_MAX, COLUMN_WIDTH_MIN,
    MAX_LAST_TABS, SORT_KEYS, TEXT_SIZE_STOPS,
};

#[path = "uistate_hidden_devices.rs"]
mod hidden_devices;
#[path = "uistate_tag_names.rs"]
mod tag_names;
pub(super) use hidden_devices::{
    clean_hidden_devices, is_hidden_devices, is_hidden_devices_patch, merge_hidden_devices,
};
pub use hidden_devices::{normalize_hidden_id, valid_hidden_id};
pub use tag_names::sanitize_tag_name;
pub(super) use tag_names::{
    clean_tag_names, is_tag_names, is_tag_names_patch, tag_name_collides_canonical,
};

pub(super) fn check(
    pairs: &[(String, Json)],
    schema: &[(&str, Rule)],
    prefix: &str,
) -> Result<(), String> {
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
            Rule::TagNames if is_tag_names_patch(value) => {}
            Rule::HiddenDevices if is_hidden_devices_patch(value) => {}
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

pub(super) fn fits(rule: &Rule, value: &Json) -> bool {
    match rule {
        Rule::Bool => value.as_bool().is_some(),
        Rule::IconPack => value.as_str().is_some_and(|id| {
            const MAX_PACK_ID_BYTES: usize = 255;
            id.len() <= MAX_PACK_ID_BYTES && (id.is_empty() || flea::custom_icons::icon_name(id))
        }),
        Rule::Word(words) => value.as_str().map(|s| words.contains(&s)).unwrap_or(false),
        // The name is always there, because ui/js/Columns.js draws it unconditionally.
        Rule::Columns => unique_keys(value, COLUMN_KEYS).is_some_and(|keys| keys.contains(&"name")),
        Rule::ColumnOrder => unique_keys(value, &COLUMN_ORDER).is_some(),
        Rule::Favourites => value.as_array().is_some(),
        Rule::HiddenDevices => is_hidden_devices(value),
        Rule::SidebarWidth => value.as_f64().is_some_and(f64::is_finite),
        // Handoff 5a stores the two panes or nothing, so a third path is a shape no restore can read.
        Rule::Pair => match value.as_array() {
            Some(items) => {
                (items.is_empty() || items.len() == 2) && every_string(value, is_a_place)
            }
            None => false,
        },
        // Absolute path, URI, or empty string; relative paths would resolve against launch CWD.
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
        Rule::TagNames => is_tag_names(value),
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

// The array's entries when each is a known column key named once, else None.
fn unique_keys<'a>(value: &'a Json, known: &[&str]) -> Option<Vec<&'a str>> {
    let mut seen: Vec<&str> = Vec::new();
    for item in value.as_array()? {
        match item.as_str() {
            Some(key) if known.contains(&key) && !seen.contains(&key) => seen.push(key),
            _ => return None,
        }
    }
    Some(seen)
}

// The whole order a stored columnOrder names: a repeated key counts where it first stands, an unknown one not at all,
// and a key left out stands just before the next named key of the shipped order. Anything else reads as shipped.
// Sample input: ["date", "mode"] reads as size, date, mode, created, kind.
pub fn column_order(stored: Option<&Json>) -> [&'static str; 5] {
    let listed = stored.and_then(Json::as_array).unwrap_or(&[]);
    let place = |key: &&str| listed.iter().position(|item| item.as_str() == Some(*key));
    let mut order = COLUMN_ORDER;
    order.sort_by_key(|key| match place(key) {
        Some(at) => (at, true),
        None => {
            let mut later = COLUMN_ORDER.iter().skip_while(|other| *other != key);
            (later.find_map(place).unwrap_or(usize::MAX), false)
        }
    });
    order
}

// Action ids from keys.toml are ASCII letters, digits, hyphen, or underscore (including camelCase).
fn is_action_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

// A remembered pane is somewhere the restore can list: an absolute path, or a URI naming its root.
pub fn is_a_place(s: &str) -> bool {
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
// Sample input: {"/files": {"key": "size", "reverse": true}}.
fn is_folder_sorts(value: &Json) -> bool {
    match value.as_object() {
        Some(pairs) => pairs
            .iter()
            .all(|(path, order)| is_a_place(path) && is_sort_order(order)),
        None => false,
    }
}

// A read keeps the entries a hand edit left valid and drops only the bad ones.
// Sample input: {"/files": {"key": "size", "reverse": true}}.
pub(super) fn clean_folder_sorts(value: &Json) -> Json {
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

pub(super) fn clean_folder_views(value: &Json) -> Json {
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

// One character-counted elided line for an error sentence so user strings never split mid-character.
const ELIDE_AT: usize = 40;
fn one_line(value: &Json) -> String {
    let rendered = jsondoc::render(value);
    let flat: String = rendered.split_whitespace().collect::<Vec<&str>>().join(" ");
    if flat.chars().count() > ELIDE_AT {
        return format!("{}...", flat.chars().take(ELIDE_AT).collect::<String>());
    }
    flat
}
