//! What Enter, Space, the arrows and a click do to the row under the cursor.
use super::page::FormStop;
use super::page::{Card, Key, PluginsPage, PIN_FOLDER};
use super::seam::{Effect, PluginsWire};
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::builtin::SHELF;
use flea::ui_logic_plugin_settings::pages::{
    self, AddCard, Row, Update, ADD_ID, REMOVE_ID, UPDATE_ID,
};
use flea::ui_logic_plugin_settings::schema::{self, Value};
use flea::ui_logic_plugin_settings::{airdrop, builtin::FLUX, flux};

// One request a card sends once its borrow ends: op, plugin and extra fields.
type Request = (&'static str, String, Vec<(&'static str, Json)>);

impl PluginsPage {
    /// A click on a row puts the cursor there and acts as Enter does.
    pub fn click(&mut self, index: usize, wire: &dyn PluginsWire) -> Effect {
        if self.card != Card::None || !self.stops(index) {
            return Effect::None;
        }
        self.put(index);
        self.activate(true, wire)
    }

    /// A row that opens a menu takes the cursor first; false while a card holds the page or the row is inert.
    pub(super) fn claim(&mut self, index: usize) -> bool {
        if self.card != Card::None || !self.stops(index) {
            return false;
        }
        self.put(index);
        true
    }

    /// A click on a row's checkbox toggles it without opening anything.
    pub fn toggle(&mut self, index: usize, wire: &dyn PluginsWire) {
        if self.card != Card::None || !self.stops(index) {
            return;
        }
        self.put(index);
        self.activate(false, wire);
    }

    /// A click on a number row's minus or plus moves it one step that way.
    pub fn nudge(&mut self, index: usize, up: bool, wire: &dyn PluginsWire) {
        if self.card != Card::None || !self.stops(index) {
            return;
        }
        self.put(index);
        self.adjust(up, wire);
    }

    /// A click on one chip of a segment row picks that value.
    pub fn pick(&mut self, index: usize, value: &str, wire: &dyn PluginsWire) {
        if self.card != Card::None {
            return;
        }
        if let Some(Row::Choice {
            id,
            available: true,
            ..
        }) = self.rows.get(index).cloned()
        {
            self.put(index);
            self.set(&id, Value::Choice(value.to_string()), wire);
        }
    }

    /// A click on the nth chip looks up its option at click time instead of cloning on paint.
    pub fn pick_option(&mut self, index: usize, option: usize, wire: &dyn PluginsWire) {
        let value = match self.rows.get(index) {
            Some(Row::Choice {
                available: true,
                values,
                ..
            }) => values.get(option).cloned(),
            _ => None,
        };
        if let Some(value) = value {
            self.pick(index, &value, wire);
        }
    }

    pub(super) fn back(&mut self) {
        self.focus = self.open.take().unwrap_or_default();
        self.cursor = None;
        self.rebuild();
    }

    fn switch(&mut self, plugin: &str, on: bool, wire: &dyn PluginsWire) {
        self.request(
            wire,
            if on { "enable" } else { "disable" },
            plugin,
            Vec::new(),
        );
    }

    // A row id names its plugin and key: shelf.<key> for the Shelf, <plugin>:<key> for a schema field.
    pub(super) fn set(&mut self, row: &str, value: Value, wire: &dyn PluginsWire) {
        if let (airdrop::RECEIVING_ID, Value::Choice(value)) = (row, &value) {
            return self.airdrop_receiving(value);
        }
        if let (flux::SERVICE_ID, Value::Choice(value)) = (row, &value) {
            return self.flux_service(value);
        }
        let (plugin, key) = match row.strip_prefix("shelf.") {
            Some(key) => (SHELF.to_string(), key.to_string()),
            None => match row.rsplit_once(':') {
                Some((plugin, key)) => (plugin.to_string(), key.to_string()),
                None => return,
            },
        };
        self.request(
            wire,
            "set",
            &plugin,
            vec![("key", Json::Str(key)), ("value", value.to_json())],
        );
    }

    pub(super) fn activate(&mut self, enter: bool, wire: &dyn PluginsWire) -> Effect {
        let Some(row) = self
            .cursor
            .filter(|&i| self.stops(i))
            .map(|i| self.rows[i].clone())
        else {
            return Effect::None;
        };
        match row {
            Row::Group { id, .. } if id == ADD_ID => {
                self.form_stop = FormStop::Field;
                self.card = Card::Add(AddCard::default());
            }
            Row::Group { id, .. } if id == PIN_FOLDER => return Effect::PinFolder,
            Row::Group {
                switch: Some(on), ..
            } => {
                if let Some(plugin) = self.open.clone() {
                    self.switch(&plugin, !on, wire);
                }
            }
            Row::Plugin { id, .. } if enter => {
                let flux = id == FLUX;
                self.open = Some(id);
                self.cursor = None;
                self.focus.clear();
                self.rebuild();
                if flux {
                    return Effect::Flux(flux::Command::Refresh);
                }
            }
            Row::Plugin { id, on, .. } => self.switch(&id, !on, wire),
            Row::Check {
                id,
                on,
                available: true,
                ..
            } => self.set(&id, Value::Bool(!on), wire),
            // A long plain choice opens its menu from the pane, which has the window; Enter never steps it.
            Row::Choice {
                values, swatches, ..
            } if super::dropdown::look(values.len(), &swatches) == super::dropdown::Look::Menu => {}
            Row::Choice { .. } | Row::Number { .. } => self.adjust(true, wire),
            Row::Field {
                id,
                label,
                value,
                placeholder,
                available: true,
                ..
            } => {
                self.form_stop = FormStop::Field;
                self.card = Card::Edit {
                    id,
                    label,
                    text: value,
                    placeholder,
                    busy: false,
                    request: None,
                    error: None,
                }
            }
            Row::Action { id, .. } if id == UPDATE_ID => {
                let open = self.open.clone();
                // A check already out answers for this press too.
                let checking = |p: &String| self.updates.get(p) == Some(&Update::Checking);
                if let Some(plugin) = open.filter(|p| !checking(p))
                    && self.request(wire, "update", &plugin, Vec::new())
                {
                    self.updates.insert(plugin, Update::Checking);
                    self.rebuild();
                }
            }
            Row::Action { id, .. } if id == REMOVE_ID => {
                if let Some(plugin) = self.open_plugin() {
                    let name = pages::name(plugin, &self.i18n);
                    self.card = Card::Remove {
                        plugin: plugin.manifest.id.clone(),
                        name,
                        stop: super::page::RemoveStop::Cancel,
                        busy: false,
                        error: None,
                    };
                }
            }
            Row::Action { id, .. } if id == airdrop::FOLDER_ID => {
                return Effect::AirdropFolder(self.airdrop_page().folder)
            }
            Row::Action { id, .. } if id == flux::FOLDER_ID => {
                return Effect::Open(self.flux.folder.clone());
            }
            Row::Action { id, .. } if id == flux::DISCOVER_ID => {
                return Effect::Flux(flux::Command::Discover);
            }
            Row::Favourite {
                path,
                available: true,
                ..
            } => return Effect::Open(path),
            _ => {}
        }
        Effect::None
    }

    // Right or Enter moves a segment to its next value and a number up a step; Left goes the other way, stopping at the ends.
    pub(super) fn adjust(&mut self, up: bool, wire: &dyn PluginsWire) {
        let Some(row) = self.cursor.map(|i| self.rows[i].clone()) else {
            return;
        };
        match row {
            Row::Choice {
                id,
                values,
                selected,
                available: true,
                ..
            } => {
                let at = values.iter().position(|v| *v == selected).unwrap_or(0);
                let next = if up {
                    (at + 1).min(values.len().saturating_sub(1))
                } else {
                    at.saturating_sub(1)
                };
                if next != at {
                    self.set(&id, Value::Choice(values[next].clone()), wire);
                }
            }
            Row::Number {
                id,
                value,
                min,
                max,
                step,
                available: true,
                ..
            } => {
                let next = if up {
                    value.saturating_add(step)
                } else {
                    value.saturating_sub(step)
                }
                .clamp(min, max);
                if next != value {
                    self.set(&id, Value::Int(next), wire);
                }
            }
            _ => {}
        }
    }

    pub fn key(&mut self, key: Key, wire: &dyn PluginsWire) -> Effect {
        let Some(key) = self.form_key(key) else {
            return Effect::None;
        };
        // A card holds the keyboard; its request goes out once the card's borrow ends.
        let mut send: Option<Request> = None;
        let mut commit: Option<(String, String)> = None;
        match &mut self.card {
            Card::Add(card) => match key {
                Key::Text(text) if !card.busy => {
                    card.text.push_str(&text);
                    card.error = None;
                }
                Key::Backspace if !card.busy => {
                    card.text.pop();
                    card.error = None;
                }
                Key::Enter if card.can_add() => {
                    card.busy = true;
                    send = Some((
                        "add",
                        String::new(),
                        vec![("source", Json::Str(card.text.trim().to_string()))],
                    ));
                }
                Key::Escape => self.card = Card::None,
                _ => {}
            },
            Card::Remove {
                plugin,
                stop,
                busy,
                error,
                ..
            } if !*busy => {
                use super::page::RemoveStop;
                match key {
                    Key::Tab | Key::BackTab => {
                        *stop = match *stop {
                            RemoveStop::Cancel => RemoveStop::Remove,
                            RemoveStop::Remove => RemoveStop::Cancel,
                        };
                    }
                    Key::ConfirmRemove | Key::Enter | Key::Space
                        if key == Key::ConfirmRemove || *stop == RemoveStop::Remove =>
                    {
                        *busy = true;
                        *error = None;
                        send = Some(("remove", plugin.clone(), Vec::new()));
                    }
                    Key::Escape | Key::Enter | Key::Space => self.card = Card::None,
                    _ => {}
                }
            }
            Card::Remove { .. } if key == Key::Escape => self.card = Card::None,
            Card::Remove { .. } => {}
            Card::Edit {
                id,
                label,
                text,
                busy,
                error,
                ..
            } => match key {
                Key::Text(typed) if !*busy => {
                    text.push_str(&typed);
                    *error = None;
                }
                Key::Backspace if !*busy => {
                    text.pop();
                    *error = None;
                }
                Key::Enter if !*busy => {
                    if !schema::valid_text(text) {
                        *error = Some(self.i18n.tr_args("plugins.invalid.field", &[label]));
                    } else {
                        *busy = true;
                        *error = None;
                        commit = Some((id.clone(), text.clone()));
                    }
                }
                Key::Escape => self.card = Card::None,
                _ => {}
            },
            Card::None => return self.list_key(key, wire),
        }
        if let Some((op, plugin, extra)) = send
            && !self.request(wire, op, &plugin, extra)
            && let Card::Remove { busy, .. } = &mut self.card
        {
            *busy = false;
        }
        if let Some((id, text)) = commit {
            let before = self.next;
            self.set(&id, Value::Text(text), wire);
            if let Card::Edit { busy, request, .. } = &mut self.card {
                if *busy && self.next > before {
                    *request = Some(self.next);
                } else {
                    *busy = false;
                    *request = None;
                }
            }
        }
        Effect::None
    }

    fn list_key(&mut self, key: Key, wire: &dyn PluginsWire) -> Effect {
        match key {
            Key::Up => self.step(false),
            Key::Down => self.step(true),
            Key::Escape if self.open.is_some() => self.back(),
            Key::Escape => return Effect::Close,
            Key::Enter => return self.activate(true, wire),
            Key::Space => return self.activate(false, wire),
            Key::Left | Key::Right => self.adjust(key == Key::Right, wire),
            Key::Backspace
            | Key::Tab
            | Key::BackTab
            | Key::ConfirmForm
            | Key::ConfirmRemove
            | Key::Text(_) => {}
        }
        Effect::None
    }
}
