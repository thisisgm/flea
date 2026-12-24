// The one-time changes a stored ui.json is owed, applied on read and recorded by its stateVersion, menuVersion, emptyVersion and nearbyVersion stamps.
use crate::jsondoc::Json;
use crate::uischema::{EMPTY_VERSION, MENU_VERSION, NEARBY_VERSION, STATE_VERSION};
use flea::ui_logic_context_menus::rows::canonical_hidden_id;
use flea::ui_logic_custom_actions::rows::ID as ACTIONS;
use flea::ui_logic_settings_pages::menus::{has_switch, SHIPPED_HIDDEN};

// Each change by the stateVersion it arrived in, oldest first; a file stamped below one has not had it.
type Step = fn(Json) -> Json;
const STEPS: &[(f64, Step)] = &[
    (1.0, show_unmounted_drives),
    (2.0, hide_new_menu_rows),
    (3.0, hide_run_rows),
    (4.0, hide_0_4_0_rows),
];

// Menu versions for the 0.4.1 row swap and the Places menu default.
const MENU_0_4_1: f64 = 1.0;
const MENU_PLACES_DEFAULT: f64 = 2.0;

// The empty folder version for the still 0.6.0 screen.
const EMPTY_STILL: f64 = 1.0;

// The nearby hosts version for the 0.6.2 default.
const NEARBY_DEFAULT: f64 = 1.0;

// The untouched menu layout before 0.4.1, with or without the older Show Thumbnails default.
const UNTOUCHED_0_4_0: &[&str] = &[
    "delete",
    "openTerminal",
    "placeMenu",
    "runScript",
    "moveto",
    "copyto",
    "properties",
    "permissions",
    "copyAs",
    "pasteAs",
    "invertSelection",
    "run",
    "openAsText",
    "openAgent",
];

// Automatic settlement must leave a newer schema for the version that understands it.
pub fn newer_than_known(found: &Json) -> bool {
    STEPS
        .last()
        .is_some_and(|(known, _)| stored_version(found) > *known)
}

// The file as found carries the stamp: the merged document already holds the shipped one in its place.
pub fn migrated(found: &Json, merged: Json) -> Json {
    let stored = stored_version(found);
    // Only a stored list the merge kept is a saved list; one that fell back is the shipped default.
    let hidden = |doc: &Json| doc.get("menu").and_then(|menu| menu.get("hidden")).cloned();
    let stored_menu = hidden(found).is_some() && hidden(found) == hidden(&merged);
    let mut state = merged;
    for (version, step) in STEPS {
        if stored < *version {
            // Menu migrations apply to a saved list, never the current unset default.
            let next = if *version >= 2.0 && !stored_menu {
                state
            } else {
                step(state)
            };
            state = with_key(next, STATE_VERSION, Json::Num(format!("{}", version)));
        }
    }
    // 0.4.0 keeps unknown keys as read, so this stamp survives a downgrade and upgrade.
    let menu_version = found
        .get(MENU_VERSION)
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if menu_version < MENU_0_4_1 && stored_menu {
        state = swap_0_4_1_rows(state, stored < 4.0);
    }
    if menu_version < MENU_PLACES_DEFAULT {
        if stored_menu {
            state = simplify_hidden_rows(state);
        }
        state = with_key(
            state,
            MENU_VERSION,
            Json::Num(MENU_PLACES_DEFAULT.to_string()),
        );
    }
    // The stamp makes this once: a switch turned back on afterwards is the operator's and stays.
    let empty_version = found
        .get(EMPTY_VERSION)
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if empty_version < EMPTY_STILL {
        for key in ["emptyFolderOmi", "emptyFolderRotate"] {
            state = with_key(state, key, Json::Bool(false));
        }
        state = with_key(state, EMPTY_VERSION, Json::Num(EMPTY_STILL.to_string()));
    }
    // 0.4.1 to 0.6.1 stored their off default in every file and no setting shows it, so this turns it on once.
    let nearby_version = found
        .get(NEARBY_VERSION)
        .and_then(Json::as_f64)
        .unwrap_or(0.0);
    if nearby_version < NEARBY_DEFAULT {
        state = with_place_on(state, "nearbyHosts");
        state = with_key(state, NEARBY_VERSION, Json::Num(NEARBY_DEFAULT.to_string()));
    }
    state
}

// Sample input: 0.3.2's {"places":{"showUnmounted":false},...} has no stamp and reads as 0; 0.3.3 writes {...,"stateVersion":1}.
fn stored_version(found: &Json) -> f64 {
    found
        .get(STATE_VERSION)
        .and_then(Json::as_f64)
        .unwrap_or(0.0)
}

// Decided in 0.3.3: turned on once for every file written before it, including one switched off in 0.3.2.
fn show_unmounted_drives(state: Json) -> Json {
    with_place_on(state, "showUnmounted")
}

fn with_place_on(state: Json, key: &str) -> Json {
    let places = state
        .get("places")
        .cloned()
        .unwrap_or(Json::Obj(Vec::new()));
    with_key(state, "places", with_key(places, key, Json::Bool(true)))
}

// A 0.3.7 file that hid "copypath" keeps hiding its replacement "copyAs" where it stood.
fn hide_new_menu_rows(state: Json) -> Json {
    let menu = state.get("menu").cloned().unwrap_or(Json::Obj(Vec::new()));
    let items = match menu.get("hidden").and_then(Json::as_array) {
        Some(items) => items.to_vec(),
        None => return state,
    };
    if items.iter().any(|item| !matches!(item, Json::Str(_))) {
        return state;
    }
    // copypath becomes copyAs where it stands; a file that held both keeps the first.
    let mut kept: Vec<String> = Vec::with_capacity(items.len() + 2);
    for item in items.iter().filter_map(Json::as_str) {
        let name = if item == "copypath" { "copyAs" } else { item };
        if name == "copyAs" && kept.iter().any(|held| held == "copyAs") {
            continue;
        }
        kept.push(name.to_string());
    }
    for owned in ["pasteAs", "invertSelection"] {
        if !kept.iter().any(|name| name == owned) {
            kept.push(owned.to_string());
        }
    }
    let hidden = Json::Arr(kept.into_iter().map(Json::Str).collect());
    with_key(state, "menu", with_key(menu, "hidden", hidden))
}

// The run card's own rows ship hidden, so a 0.3.8 file that never named them hides them once.
fn hide_run_rows(state: Json) -> Json {
    let menu = state.get("menu").cloned().unwrap_or(Json::Obj(Vec::new()));
    let items = match menu.get("hidden").and_then(Json::as_array) {
        Some(items) => items.to_vec(),
        None => return state,
    };
    if items.iter().any(|item| !matches!(item, Json::Str(_))) {
        return state;
    }
    let mut kept: Vec<String> = items
        .iter()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect();
    for owned in ["run", "openAsText"] {
        if !kept.iter().any(|name| name == owned) {
            kept.push(owned.to_string());
        }
    }
    let hidden = Json::Arr(kept.into_iter().map(Json::Str).collect());
    with_key(state, "menu", with_key(menu, "hidden", hidden))
}

// Open in Agent ships off, so a stored list that never named it hides it once.
fn hide_0_4_0_rows(state: Json) -> Json {
    let menu = state.get("menu").cloned().unwrap_or(Json::Obj(Vec::new()));
    let items = match menu.get("hidden").and_then(Json::as_array) {
        Some(items) => items.to_vec(),
        None => return state,
    };
    if items.iter().any(|item| !matches!(item, Json::Str(_))) {
        return state;
    }
    let mut kept: Vec<String> = items
        .iter()
        .filter_map(Json::as_str)
        .map(str::to_string)
        .collect();
    if !kept.iter().any(|name| name == "openAgent") {
        kept.push("openAgent".into());
    }
    let hidden = Json::Arr(kept.into_iter().map(Json::Str).collect());
    with_key(state, "menu", with_key(menu, "hidden", hidden))
}

// 0.4.1 shows Properties and Permissions and takes the two view rows off the file menu, once, on a list equal to one an untouched file holds; any other list is kept exactly as saved.
fn swap_0_4_1_rows(state: Json, pre_actions: bool) -> Json {
    let menu = state.get("menu").cloned().unwrap_or(Json::Obj(Vec::new()));
    let items = match menu.get("hidden").and_then(Json::as_array) {
        Some(items) => items.to_vec(),
        None => return state,
    };
    if items.iter().any(|item| !matches!(item, Json::Str(_))) {
        return state;
    }
    let mut held: Vec<&str> = items
        .iter()
        .filter_map(Json::as_str)
        .filter(|id| !matches!(*id, ACTIONS | "extThumbs"))
        .collect();
    held.sort_unstable();
    let mut shipped = UNTOUCHED_0_4_0.to_vec();
    shipped.sort_unstable();
    let thumbnails = items
        .iter()
        .filter(|item| item.as_str() == Some("extThumbs"))
        .count();
    // Older migrations could have already saved the Actions ID alongside the pre-0.3.6 defaults.
    let allows_old_default = pre_actions || items.iter().any(|item| item.as_str() == Some(ACTIONS));
    if held != shipped || !(thumbnails == 1 || (thumbnails == 0 && allows_old_default)) {
        return state;
    }
    let mut kept: Vec<Json> = items
        .into_iter()
        .filter(|item| !matches!(item.as_str(), Some("properties" | "permissions")))
        .collect();
    kept.extend(["toggleHidden", "toggleLangMarks"].map(|id| Json::Str(id.into())));
    with_key(state, "menu", with_key(menu, "hidden", Json::Arr(kept)))
}

// Compare the effective historical sets, then discard legacy hides for rows the switches no longer control.
fn simplify_hidden_rows(state: Json) -> Json {
    let Some(menu) = state.get("menu").cloned() else {
        return state;
    };
    let Some(items) = menu.get("hidden").and_then(Json::as_array) else {
        return state;
    };
    let mut seen = std::collections::HashSet::new();
    let held: Vec<_> = items
        .iter()
        .filter_map(Json::as_str)
        .map(canonical_hidden_id)
        .filter(|id| seen.insert(*id))
        .collect();
    let untouched = seen.contains("placeMenu")
        && seen
            .iter()
            .all(|id| matches!(*id, "placeMenu" | ACTIONS) || SHIPPED_HIDDEN.contains(id))
        && SHIPPED_HIDDEN
            .iter()
            .all(|id| *id == "extThumbs" || seen.contains(id));

    // Update the old layout independently of any saved Actions choice.
    let kept = if untouched {
        let mut shipped = SHIPPED_HIDDEN.to_vec();
        if seen.contains(ACTIONS) {
            shipped.push(ACTIONS);
        }
        shipped
    } else {
        held.into_iter()
            .filter(|id| SHIPPED_HIDDEN.contains(id) || has_switch(id))
            .collect()
    };
    let hidden = Json::Arr(kept.into_iter().map(|id| Json::Str(id.into())).collect());
    with_key(state, "menu", with_key(menu, "hidden", hidden))
}

// Replaced where it stands, so the key order a rewrite renders is the merge's and not this file's.
fn with_key(object: Json, key: &str, value: Json) -> Json {
    let Json::Obj(mut pairs) = object else {
        return object;
    };
    match pairs.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => pairs.push((key.to_string(), value)),
    }
    Json::Obj(pairs)
}

#[cfg(test)]
#[path = "uimigrate_empty_tests.rs"]
mod empty_tests;
#[cfg(test)]
#[path = "uimigrate_nearby_tests.rs"]
mod nearby_tests;
#[cfg(test)]
#[path = "uimigrate_tests.rs"]
mod tests;
