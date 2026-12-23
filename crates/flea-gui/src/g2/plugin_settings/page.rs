//! The Plugins section's state: the installed list, one plugin's page, the Add and Remove cards, and replies matched by request id.
use super::seam::{Effect, PluginsWire};
use flea::i18n::I18n;
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::manifest::Invalid;
use flea::ui_logic_plugin_settings::pages::{self, AddCard, Row, Update};
use flea::ui_logic_plugin_settings::sentence_key;
use flea::ui_logic_plugin_settings::wire::{self, Plugin, Reply};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Card {
    #[default]
    None,
    Add(AddCard),
    Remove {
        plugin: String,
        name: String,
        stop: RemoveStop,
        busy: bool,
        error: Option<String>,
    },
    /// A plugin's text setting under edit: its row id, label, draft, hint, save state and error.
    Edit {
        id: String,
        label: String,
        text: String,
        placeholder: String,
        busy: bool,
        request: Option<u64>,
        error: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveStop {
    Cancel,
    Remove,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FormStop {
    #[default]
    Field,
    Cancel,
    Action,
}

/// The keys the section acts on, named after the G1 key table's actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Escape,
    Backspace,
    Tab,
    BackTab,
    ConfirmForm,
    ConfirmRemove,
    Text(String),
}

/// The Shelf page's Pinned heading, whose action pins the folder in view.
pub(super) const PIN_FOLDER: &str = "pinFolder";

pub struct PluginsPage {
    pub(super) i18n: Arc<I18n>,
    pub(super) plugins: Vec<Plugin>,
    pub(super) open: Option<String>,
    pub(super) rows: Vec<Row>,
    has_marks: bool,
    pub(super) cursor: Option<usize>,
    // The row id the cursor follows across a rebuild.
    pub(super) focus: String,
    // A plugin just added: the cursor lands on its row once a listing carries it.
    pub(super) want: Option<String>,
    pub(super) next: u64,
    pub(super) listed: u64,
    pub(super) pending: HashMap<u64, String>,
    pub(super) updates: HashMap<String, Update>,
    pub(super) card: Card,
    pub(crate) form_stop: FormStop,
    pub(super) flux: flea::ui_logic_plugin_settings::flux::Page,
    pub(super) airdrop: flea::ui_logic_plugin_settings::airdrop::Page,
    // What a chip pick or a key asked of the host, sent once the pane has the event.
    pub(super) effect: Effect,
}

impl PluginsPage {
    pub fn new(i18n: Arc<I18n>) -> Self {
        Self {
            i18n,
            plugins: Vec::new(),
            open: None,
            rows: Vec::new(),
            has_marks: false,
            cursor: None,
            focus: String::new(),
            want: None,
            next: 0,
            listed: 0,
            pending: HashMap::new(),
            updates: HashMap::new(),
            card: Card::None,
            form_stop: FormStop::Field,
            airdrop: Default::default(),
            flux: Default::default(),
            effect: Effect::None,
        }
    }

    /// Asks for the installed list; the section shows nothing until it arrives.
    pub fn start(&mut self, wire: &dyn PluginsWire) {
        self.request(wire, "list", "", Vec::new());
    }

    pub fn set_catalog(&mut self, i18n: Arc<I18n>) {
        self.i18n = i18n;
        self.rebuild();
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    pub fn card(&self) -> &Card {
        &self.card
    }

    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    pub fn open_plugin(&self) -> Option<&Plugin> {
        let id = self.open.as_deref()?;
        self.plugins.iter().find(|p| p.manifest.id == id)
    }

    /// The pane's title: Plugins on the list, the plugin's name on its page.
    pub fn title(&self) -> String {
        match self.open_plugin() {
            Some(plugin) => pages::name(plugin, &self.i18n),
            None => self.i18n.tr("plugins.title"),
        }
    }

    pub fn catalog(&self) -> &I18n {
        &self.i18n
    }

    pub(super) fn request(
        &mut self,
        wire: &dyn PluginsWire,
        op: &str,
        plugin: &str,
        mut extra: Vec<(&str, Json)>,
    ) -> bool {
        if matches!(op, "enable" | "disable" | "set" | "remove" | "update") {
            let Some(displayed) = self.plugins.iter().find(|p| p.manifest.id == plugin) else {
                return false;
            };
            extra.insert(
                0,
                ("expectedIdentity", Json::Str(displayed.identity.clone())),
            );
        }
        self.next += 1;
        if wire
            .send(wire::request_line(self.next, op, plugin, extra))
            .is_err()
        {
            self.failed();
            return false;
        }
        self.pending.insert(self.next, op.to_string());
        true
    }

    fn sentence(&self, error: &Invalid) -> String {
        self.i18n
            .tr_args(&sentence_key(error.code), &[&error.detail])
    }

    /// One reply line; false when it changed nothing, as for a malformed or stale line.
    pub fn receive(&mut self, line: &str) -> bool {
        match wire::parse(line) {
            Ok(Reply::Listing(listing)) => {
                // Every op answers with a listing under its own id, so an older id is a superseded state.
                if listing.id < self.listed {
                    return false;
                }
                self.listed = listing.id;
                if matches!(self.card, Card::Edit { .. } | Card::Remove { .. })
                    && let Some(open) = self.open_plugin()
                    && !listing
                        .plugins
                        .iter()
                        .any(|p| p.manifest.id == open.manifest.id && p.identity == open.identity)
                {
                    self.card = Card::None;
                }
                self.plugins = listing.plugins;
                if self.open_plugin().is_none() {
                    self.open = None;
                }
                self.rebuild();
                true
            }
            Ok(Reply::Outcome(outcome)) => {
                let Some(op) = self.pending.remove(&outcome.id) else {
                    return false;
                };
                let error = outcome.error.as_ref().map(|e| self.sentence(e));
                match (op.as_str(), &mut self.card) {
                    ("add", Card::Add(card)) if card.busy => match error {
                        Some(sentence) => {
                            card.busy = false;
                            card.error = Some(sentence);
                        }
                        None => {
                            self.card = Card::None;
                            self.want = Some(outcome.plugin.clone());
                        }
                    },
                    (
                        "remove",
                        Card::Remove {
                            busy, error: shown, ..
                        },
                    ) if *busy => match error {
                        Some(sentence) => {
                            *busy = false;
                            *shown = Some(sentence);
                        }
                        None => {
                            self.card = Card::None;
                            self.focus = outcome.plugin.clone();
                            self.open = None;
                        }
                    },
                    (
                        "set",
                        Card::Edit {
                            busy,
                            request,
                            error: shown,
                            ..
                        },
                    ) if *busy && *request == Some(outcome.id) => match error {
                        Some(sentence) => {
                            *busy = false;
                            *request = None;
                            *shown = Some(sentence);
                        }
                        None => self.card = Card::None,
                    },
                    ("update", _) => {
                        let state = match error {
                            Some(_) => Update::Failed,
                            None => Update::Current(outcome.version.clone()),
                        };
                        self.updates.insert(outcome.plugin.clone(), state);
                    }
                    _ => return false,
                }
                self.rebuild();
                true
            }
            Err(_) => false,
        }
    }

    /// The backend went away: nothing pending can answer, so every busy state settles.
    pub fn failed(&mut self) {
        self.pending.clear();
        for state in self.updates.values_mut() {
            if *state == Update::Checking {
                *state = Update::Failed;
            }
        }
        match &mut self.card {
            Card::Add(card) => card.busy = false,
            Card::Remove { busy, .. } => *busy = false,
            Card::Edit { busy, request, .. } => {
                *busy = false;
                *request = None;
            }
            Card::None => {}
        }
        self.rebuild();
    }

    pub(super) fn rebuild(&mut self) {
        self.rows = match self.open_plugin() {
            Some(plugin) => {
                let update = self
                    .updates
                    .get(&plugin.manifest.id)
                    .cloned()
                    .unwrap_or_default();
                pages::page_rows_with_facts(
                    plugin,
                    &update,
                    Some(&self.airdrop),
                    &self.flux,
                    &self.i18n,
                )
            }
            None => pages::list_rows(&self.plugins, &self.i18n),
        };
        self.has_marks = self.rows.iter().any(|row| match row {
            Row::Plugin { .. } | Row::Favourite { .. } => true,
            Row::Check { glyph, .. }
            | Row::Choice { glyph, .. }
            | Row::Field { glyph, .. }
            | Row::Action { glyph, .. } => !glyph.is_empty(),
            _ => false,
        });
        let wanted = self
            .want
            .as_deref()
            .and_then(|w| (0..self.rows.len()).find(|&i| self.stops(i) && self.rows[i].id() == w));
        if wanted.is_some() {
            self.want = None;
        }
        let found = wanted.or_else(|| {
            (0..self.rows.len()).find(|&i| {
                !self.focus.is_empty()
                    && self.rows[i].id() == self.focus
                    && (self.stops(i)
                        || (self.open.as_deref()
                            == Some(flea::ui_logic_plugin_settings::builtin::FLUX)
                            && super::flux::keeps_focus(&self.focus)))
            })
        });
        self.cursor = found.or_else(|| self.near(self.cursor.unwrap_or(0)));
        self.focus = self
            .cursor
            .map(|i| self.rows[i].id().to_string())
            .unwrap_or_default();
    }

    /// True when a row on this page draws a leading mark, so every label keeps the mark column. A page with none
    /// sets its labels, hints and blocks on the headings' edge, one left rail and one right rail.
    pub fn gutter(&self) -> bool {
        self.has_marks
    }

    /// A row the cursor stops on: a focusable one, and the Pinned heading's action only while its Shelf is on.
    pub(super) fn stops(&self, index: usize) -> bool {
        self.rows.get(index).is_some_and(|row| {
            row.focusable()
                && (row.id() != PIN_FOLDER || self.open_plugin().is_some_and(|p| p.enabled))
        })
    }

    // The focusable row at or after index, else the last one before it.
    fn near(&self, index: usize) -> Option<usize> {
        let after = (index..self.rows.len()).find(|&i| self.stops(i));
        after.or_else(|| {
            (0..index.min(self.rows.len()))
                .rev()
                .find(|&i| self.stops(i))
        })
    }

    pub(super) fn put(&mut self, index: usize) {
        self.cursor = Some(index);
        self.focus = self.rows[index].id().to_string();
    }

    pub(super) fn step(&mut self, down: bool) {
        let Some(at) = self.cursor else { return };
        let next = if down {
            (at + 1..self.rows.len()).find(|&i| self.stops(i))
        } else {
            (0..at).rev().find(|&i| self.stops(i))
        };
        if let Some(next) = next {
            self.put(next);
        }
    }
}
