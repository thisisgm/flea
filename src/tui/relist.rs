//! The open folder's re-list after another program changed it: at once after quiet, rested while changes keep coming.
use super::{actions, input::Key, keymap::Map, model::Model, wire::Wire};
use flea::relistpace::Pace;
use std::{
    collections::VecDeque,
    io,
    time::{Duration, Instant},
};

const MAX_PENDING_KEYS: usize = 64;

#[derive(Default)]
pub(super) struct Input {
    active: bool,
    keys: VecDeque<Key>,
}

impl Input {
    pub(super) fn start(&mut self, same_folder: bool) {
        self.active = same_folder;
        if !same_folder {
            self.keys.clear();
        }
    }
}

fn rows_ready(model: &Model) -> bool {
    model.rows.contains_key(&model.cursor)
        || model.total == 0
        || super::filter::answered(model).is_some_and(<[usize]>::is_empty)
}

fn waiting_for_relist(model: &Model) -> bool {
    model.pending.is_some() || model.held || model.name_filter.waiting || !rows_ready(model)
}

fn handles_directly(model: &Model, key: &Key, map: &Map, action: &str) -> bool {
    model.choose_pending
        || model.combining.card.is_some()
        || model.converting.card.is_some()
        || model.printing.card.is_some()
        || model.deletion.is_some()
        || (!model.menu && !model.menu_action.is_empty() && model.menu_action != "menu")
        || model.prompts.question.is_some()
        || model.menu
        || model.places.is_open()
        || model.sheet
        || model.prompts.trash.is_some()
        || model.editor.is_some()
        || model.preview_focus
        || model.quicklook
        || matches!(action, "keymapSheet" | "suspend")
        || super::fuzzy_jump::cycle(model, key, map, &model.key_arm).is_some()
}

pub(super) fn buffer_key(model: &mut Model, key: &Key, map: &Map) -> bool {
    if !model.relist.input.active || key.pointer.is_some() {
        return false;
    }
    if model.fuzzy_jump.holds() {
        model.relist.input.keys.clear();
        return false;
    }
    if model.relist.input.keys.is_empty() && !waiting_for_relist(model) {
        model.relist.input.start(false);
        return false;
    }
    let action = map.action(key, &model.preset);
    if key.name == "Escape" || action == "escape" {
        model.relist.input.keys.clear();
        return false;
    }
    if model.relist.input.keys.is_empty() && handles_directly(model, key, map, &action) {
        return false;
    }
    if model.editor.is_none() && matches!(action.as_str(), "quit" | "quitNoCwd") {
        // A queued query opener makes q text on replay. Otherwise quit cancels the queue now.
        let opens_editor = model.relist.input.keys.iter().any(|queued| {
            matches!(
                map.action(queued, &model.preset).as_str(),
                "filter" | "jumpTo" | "search" | "searchContents" | "pathBar" | "rename"
            )
        });
        if !opens_editor {
            model.relist.input.start(false);
            return false;
        }
    }
    if model.relist.input.keys.len() < MAX_PENDING_KEYS {
        model.relist.input.keys.push_back(key.clone());
    }
    true
}

pub(super) fn replay_keys(model: &mut Model, map: &Map, wire: &mut Wire) -> io::Result<bool> {
    let mut replayed = false;
    while model.relist.input.active
        && model.pending.is_none()
        && model.restore_path.is_none()
        && !model.held
        && (model.editor.is_some()
            || (!model.name_filter.waiting && !model.fuzzy_jump.holds() && rows_ready(model)))
    {
        let Some(key) = model.relist.input.keys.pop_front() else {
            model.relist.input.start(false);
            break;
        };
        actions::dispatch_key(model, &key, map, wire)?;
        replayed = true;
        if model.quit {
            model.relist.input.start(false);
        }
    }
    Ok(replayed)
}

pub struct Relist {
    pub(super) input: Input,
    pub clock: fn() -> Instant,
    origin: Instant,
    pace: Pace,
    owed: bool,
    // The user's own operation asked while a list was out, so its re-list rests for nothing.
    own: bool,
}

impl Default for Relist {
    fn default() -> Self {
        Self {
            input: Input::default(),
            clock: Instant::now,
            origin: Instant::now(),
            pace: Pace::default(),
            owed: false,
            own: false,
        }
    }
}

impl Relist {
    fn now(&self) -> u64 {
        (self.clock)()
            .saturating_duration_since(self.origin)
            .as_millis() as u64
    }

    fn due(&self) -> u64 {
        if self.own {
            0
        } else {
            self.pace.after(0)
        }
    }

    /// The list that goes out covers every change told so far.
    pub fn sent(&mut self) {
        self.owed = false;
        self.own = false;
    }

    /// The user's own operation wants the list again, and one is out already.
    pub fn again(&mut self) {
        self.owed = true;
        self.own = true;
    }

    /// The list out answered; `same` is false when it opened another folder.
    pub fn landed(&mut self, same: bool) {
        self.pace.landed(self.now());
        if !same {
            self.pace = Pace::default();
            self.sent();
        }
    }
}

impl Model {
    pub fn folder_changed(&mut self, wire: &mut Wire) -> io::Result<()> {
        self.relist.owed = true;
        self.relist_due(wire)
    }

    fn relist_waits(&self) -> bool {
        self.relist.owed
            && self.relist.input.keys.is_empty()
            && self.pending.is_none()
            && !self.choose_pending
            && self.search.is_empty()
            && self.prompts.trash.is_none()
    }

    /// Pays the re-list owed once its rest is over.
    pub fn relist_due(&mut self, wire: &mut Wire) -> io::Result<()> {
        let now = self.relist.now();
        if !self.relist_waits() || now < self.relist.due() {
            return Ok(());
        }
        self.restore_cursor = Some(self.cursor);
        if self.menu_action != "deleteRestore" {
            self.restore_path = self.current_path();
        }
        let own = self.relist.own;
        self.open(self.path.clone(), wire)?;
        if !own {
            self.relist.pace.asked(now);
        }
        Ok(())
    }

    pub fn relist_deadline(&self) -> Option<Instant> {
        self.relist_waits()
            .then(|| self.relist.origin + Duration::from_millis(self.relist.due()))
    }
}

#[cfg(test)]
#[path = "relist_tests.rs"]
mod tests;
