//! Keyboard-accessible Places & Favorites overlay reading the shared GUI Favorites store.
use super::{
    actions,
    input::{Key, WHEEL_DOWN, WHEEL_UP},
    keymap::Map,
    model::Model,
    render::cards,
    trashview,
    wire::Wire,
    words::{self, Text},
};
use crate::jsondoc::Json;
use flea::jsondoc::{self as lib_json, Json as LibJson};
use flea::ui_logic_rail_places::rail::RecordError;
use std::io;
use std::path::{Path, PathBuf};

#[path = "places_draw.rs"]
mod draw;
#[path = "places_paths.rs"]
mod paths;
#[path = "places_probe.rs"]
mod probe;
#[path = "places_sources.rs"]
mod sources;

pub use draw::{draw, Glyph};
pub use sources::Snapshot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Places,
    Favorites,
    Network,
    Devices,
}

impl Section {
    pub fn heading_key(self) -> &'static str {
        match self {
            Self::Places => "places.heading.places",
            Self::Favorites => "places.heading.favorites",
            Self::Network => "settings.places.network",
            Self::Devices => "settings.places.devices",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Path(PathBuf),
    Trash,
    Network(String),
    Invalid { label: String, reason: RecordError },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryKey {
    Path(Section, PathBuf),
    Trash,
    Favorite { label: String, raw_path: String },
    Network(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub section: Section,
    pub key: EntryKey,
    pub label_key: &'static str,
    pub label: String,
    pub detail: String,
    pub glyph: Glyph,
    pub target: Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Heading(&'static str),
    Gap,
    Entry(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelectionOrigin {
    Auto,
    User,
}

pub struct Picker {
    pub entries: Vec<Entry>,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub top: usize,
    selection: SelectionOrigin,
    snap: Snapshot,
    settings: LibJson,
    probe: Option<probe::Probe>,
}

#[derive(Default)]
pub struct State {
    settings_json: String,
    open: Option<Picker>,
}

impl State {
    pub fn new(settings: &Json) -> Self {
        Self {
            settings_json: crate::jsondoc::render(settings),
            open: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn running(&self) -> bool {
        self.open.as_ref().is_some_and(|p| p.probe.is_some())
    }

    pub fn picker(&self) -> Option<&Picker> {
        self.open.as_ref()
    }
}

#[cfg(test)]
fn to_lib_json(value: &Json) -> LibJson {
    lib_json::parse(&crate::jsondoc::render(value)).unwrap_or(LibJson::Null)
}

pub fn open(m: &mut Model) {
    let settings = lib_json::parse(&m.places.settings_json).unwrap_or(LibJson::Null);
    let snap = Snapshot::immediate();
    open_with_snapshot_lib(m, settings, snap, true);
}

#[cfg(test)]
pub fn open_with_snapshot(m: &mut Model, settings: Json, snap: Snapshot) {
    open_with_snapshot_lib(m, to_lib_json(&settings), snap, false);
}

fn open_with_snapshot_lib(m: &mut Model, settings: LibJson, snap: Snapshot, start_probe: bool) {
    cards::probe(&m.rounded);
    let entries = sources::collect(&settings, &snap);
    let rows = draw::build_rows(&entries);
    let cursor = initial_cursor(&entries, &m.path, m.prompts.trash.is_some());
    let probe = if start_probe {
        probe::Probe::start(
            m.store.clone(),
            snap.home.clone(),
            m.places.settings_json.clone(),
        )
    } else {
        None
    };
    let mut picker = Picker {
        entries,
        rows,
        cursor,
        top: 0,
        selection: SelectionOrigin::Auto,
        snap,
        settings,
        probe,
    };
    let card = draw::card(m, &picker);
    ensure_visible(&mut picker, card.shown);
    m.places.open = Some(picker);
}

pub fn close(m: &mut Model) {
    m.places.open = None;
}

pub fn resize(m: &mut Model) {
    let Some(shown) = m
        .places
        .open
        .as_ref()
        .map(|picker| draw::card(m, picker).shown)
    else {
        return;
    };
    if let Some(picker) = m.places.open.as_mut() {
        picker.top = draw::visible_top(picker, shown);
    }
}

pub fn poll(m: &mut Model) {
    if !m.places.running() {
        return;
    }
    let Some(mut picker) = m.places.open.take() else {
        return;
    };
    let previous = (picker.selection == SelectionOrigin::User)
        .then(|| picker.entries.get(picker.cursor).map(|e| e.key.clone()))
        .flatten();
    let mut updated = false;
    while let Some(state) = picker.probe.as_ref().map(probe::Probe::poll) {
        match state {
            probe::Poll::Pending => break,
            probe::Poll::Disconnected => {
                picker.probe = None;
                break;
            }
            probe::Poll::Ready(update) => {
                if let Some(json_text) = update.settings_json {
                    m.places.settings_json = json_text;
                    picker.settings =
                        lib_json::parse(&m.places.settings_json).unwrap_or(LibJson::Null);
                }
                picker.snap = update.snap;
                updated = true;
            }
        }
    }
    if updated {
        picker.entries = sources::collect(&picker.settings, &picker.snap);
        picker.rows = draw::build_rows(&picker.entries);
        picker.cursor = previous
            .and_then(|key| picker.entries.iter().position(|e| e.key == key))
            .unwrap_or_else(|| initial_cursor(&picker.entries, &m.path, m.prompts.trash.is_some()));
        let card = draw::card(m, &picker);
        picker.top = if picker.selection == SelectionOrigin::User {
            draw::visible_top(&picker, card.shown)
        } else {
            draw::revealed_top(&picker, card.shown)
        };
    }
    m.places.open = Some(picker);
}

pub fn key(m: &mut Model, key: &Key, map: &Map, wire: &mut Wire, armed: &str) -> io::Result<()> {
    let Some(picker) = m.places.open.as_ref() else {
        return Ok(());
    };
    let card = draw::card(m, picker);
    if let Some(pointer) = &key.pointer {
        if pointer.released {
            return Ok(());
        }
        if matches!(pointer.button, WHEEL_UP | WHEEL_DOWN) {
            if let Some(picker) = m.places.open.as_mut()
                && !picker.entries.is_empty()
            {
                let last = picker.entries.len() - 1;
                picker.cursor = if pointer.button == WHEEL_UP {
                    picker.cursor.saturating_sub(1)
                } else {
                    (picker.cursor + 1).min(last)
                };
                picker.selection = SelectionOrigin::User;
                ensure_visible(picker, card.shown);
            }
            return Ok(());
        }
        if let Some(index) = draw::hit_entry(m, picker, pointer.x, pointer.y) {
            if pointer.motion || pointer.button == 0 {
                if let Some(picker) = m.places.open.as_mut() {
                    picker.cursor = index;
                    picker.selection = SelectionOrigin::User;
                }
                if pointer.button == 0 && !pointer.motion {
                    return activate(m, wire);
                }
            }
            return Ok(());
        }
        if pointer.button == 0 && !pointer.motion && !card.contains(pointer.x, pointer.y) {
            close(m);
        }
        return Ok(());
    }

    let panel = map.in_context(key, &m.preset, "panel");
    let direct = super::preview_keys::listing_action(m, key, map, "", &panel);
    if matches!(direct.as_str(), "escape" | "quit" | "quitNoCwd") {
        close(m);
        return Ok(());
    }
    let action = if armed.is_empty() {
        direct
    } else {
        super::preview_keys::listing_action(m, key, map, armed, &panel)
    };
    if matches!(action.as_str(), "escape" | "sidebar" | "quit" | "quitNoCwd") {
        close(m);
        return Ok(());
    }
    if panel == "open" || action == "open" {
        return activate(m, wire);
    }
    if action == "prefix:g" || (action == "cursorFirstArm" && armed != action) {
        m.key_arm = action;
        return Ok(());
    }
    let page = card.shown.max(1);
    let Some(picker) = m.places.open.as_mut() else {
        return Ok(());
    };
    if picker.entries.is_empty() {
        return Ok(());
    }
    let last = picker.entries.len() - 1;
    let next = match action.as_str() {
        "cursorDown" => Some((picker.cursor + 1).min(last)),
        "cursorUp" => Some(picker.cursor.saturating_sub(1)),
        "pageDown" => Some((picker.cursor + page).min(last)),
        "pageUp" => Some(picker.cursor.saturating_sub(page)),
        "halfPageDown" => Some((picker.cursor + (page / 2).max(1)).min(last)),
        "halfPageUp" => Some(picker.cursor.saturating_sub((page / 2).max(1))),
        "first" | "cursorFirst" | "cursorFirstArm" => Some(0),
        "last" | "cursorLast" => Some(last),
        _ => None,
    };
    if let Some(next) = next {
        picker.cursor = next;
        picker.selection = SelectionOrigin::User;
        ensure_visible(picker, card.shown);
    }
    Ok(())
}

fn activate(m: &mut Model, wire: &mut Wire) -> io::Result<()> {
    let target = m
        .places
        .open
        .as_ref()
        .and_then(|picker| picker.entries.get(picker.cursor))
        .map(|entry| entry.target.clone());
    close(m);
    let Some(target) = target else {
        return Ok(());
    };
    match target {
        Target::Trash => trashview::open(m, wire),
        Target::Path(path) => actions::navigate(m, path, wire),
        Target::Network(_) => {
            m.fail_key("path.network_unavailable");
            Ok(())
        }
        Target::Invalid { label, reason } => {
            m.fail_text(words::args(
                "places.favorite.open_failed",
                vec![label.into(), Text::Key(reason.key())],
            ));
            Ok(())
        }
    }
}

fn initial_cursor(entries: &[Entry], current: &Path, in_trash: bool) -> usize {
    if in_trash && let Some(pos) = entries.iter().position(|e| e.target == Target::Trash) {
        return pos;
    }
    let mut best: Option<(usize, usize)> = None;
    for (index, entry) in entries.iter().enumerate() {
        if let Target::Path(path) = &entry.target {
            let matches = if path == Path::new("/") {
                current == path
            } else {
                current.starts_with(path)
            };
            if matches {
                let depth = path.as_os_str().len();
                if best.is_none_or(|(_, prev)| depth > prev) {
                    best = Some((index, depth));
                }
            }
        }
    }
    best.map_or(0, |(index, _)| index)
}

fn ensure_visible(picker: &mut Picker, shown: usize) {
    picker.top = draw::revealed_top(picker, shown);
}

#[cfg(test)]
#[path = "places_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "places_render_tests.rs"]
mod render_tests;

#[cfg(test)]
#[path = "places_probe_tests.rs"]
mod probe_tests;

#[cfg(test)]
#[path = "places_poll_tests.rs"]
mod poll_tests;

#[cfg(test)]
#[path = "places_hidden_tests.rs"]
mod hidden_tests;
