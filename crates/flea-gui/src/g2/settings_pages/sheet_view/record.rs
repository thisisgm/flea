//! A recording owns the exact file version it started from, even across watcher notifications.
use super::{plan::modifier_key, Request, SheetView};
use crate::window::input::{event_inputs, modifiers, read_inputs};
use flea::keys::user::{
    write::{self, Change, Seen},
    Chord, Refusal, Stroke,
};
use gpui::{Context, KeyDownEvent, Window};

#[derive(Default)]
pub(super) enum Edit {
    #[default]
    Idle,
    Recording {
        action: String,
        seen: Seen,
    },
    Conflict {
        owner: String,
        action: String,
        chord: String,
        seen: Seen,
        change: Change,
        // The sheet's `epoch` when the offer was made: another preset, layout or language may give the chord another owner.
        epoch: u32,
    },
    ResetAll {
        count: usize,
        seen: Seen,
        change: Change,
    },
    Saving,
    Error(&'static str),
}

impl Edit {
    pub(super) fn target(&self) -> Option<&str> {
        match self {
            Self::Recording { action, .. } | Self::Conflict { action, .. } => Some(action),
            _ => None,
        }
    }
}

impl SheetView {
    pub(crate) fn editing(&self) -> bool {
        !matches!(self.edit, Edit::Idle)
    }

    fn snapshot(&self) -> Result<Seen, Refusal> {
        let bindings = &self.sheet.bindings;
        if bindings.facts.keys.problems.iter().any(|p| p.line == 0) {
            return Err(Refusal::Unreadable);
        }
        bindings.seen.clone().ok_or(Refusal::Unreadable)
    }

    pub(super) fn begin(&mut self, action: &str) {
        if !self.sheet.can_bind(action) {
            return;
        }
        self.sheet.clear_press();
        self.sheet.bindings.over = None;
        match self.snapshot() {
            Ok(seen) => {
                self.edit = Edit::Recording {
                    action: action.into(),
                    seen,
                }
            }
            Err(error) => self.failure(error),
        }
    }

    fn failure(&mut self, error: Refusal) {
        self.edit = Edit::Error(match error {
            Refusal::Changed => "keys.edit.changed",
            Refusal::Unreadable => "settings.hint.key_file",
            Refusal::Chord(_) => "keys.edit.unavailable",
            Refusal::Failed(_) | Refusal::Full => "keys.edit.failed",
        });
    }

    fn save(&mut self, seen: Seen, change: Change, cx: &mut Context<Self>) {
        self.edit = Edit::Saving;
        cx.emit(Request::SaveKeys(seen, change));
        cx.notify();
    }

    pub(crate) fn saved(&mut self, result: Result<write::Saved, Refusal>) {
        self.cancel();
        if let Err(error) = result {
            self.failure(error);
        }
    }

    pub(super) fn reset(&mut self, action: Option<&str>, cx: &mut Context<Self>) {
        self.sheet.hover = None;
        let keys = &self.sheet.bindings.facts.keys;
        let change = action.map_or_else(
            || keys.reset_all(),
            |action| Change {
                drop: self.sheet.custom_entries(action).collect(),
                ..Change::default()
            },
        );
        match self.snapshot() {
            Ok(seen) if action.is_none() => {
                self.edit = Edit::ResetAll {
                    seen,
                    change,
                    count: keys.bindings.len(),
                };
            }
            Ok(seen) => self.save(seen, change, cx),
            Err(error) => self.failure(error),
        }
        cx.notify();
    }

    /// An offer names the action a chord belonged to when it was made. Once the preset, the layout, the language or
    /// the user's keys change, the chord may belong to another, so the offer ends unwritten.
    /// True when it ended one.
    pub(super) fn expire(&mut self) -> bool {
        let stale = matches!(&self.edit, Edit::Conflict { epoch, .. } if *epoch != self.sheet.bindings.epoch);
        if stale {
            self.failure(Refusal::Changed);
        }
        stale
    }

    pub(super) fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.expire() {
            cx.notify();
        } else if let Edit::Conflict { seen, change, .. } | Edit::ResetAll { seen, change, .. } =
            std::mem::take(&mut self.edit)
        {
            self.save(seen, change, cx);
        }
    }

    pub(super) fn cancel(&mut self) {
        self.edit = Edit::Idle;
        self.sheet.clear_press();
    }

    pub(crate) fn edit_key(
        &mut self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.editing() {
            if self.sheet.editable()
                && self.sheet.chosen()
                && event.keystroke.key == "enter"
                && !event.is_held
                && event.keystroke.modifiers == gpui::Modifiers::none()
                && self.editor.entry.marked.is_none()
                && let Some(row) = self.sheet.ranked.get(self.sheet.cursor)
            {
                self.begin(&row.action.clone());
                cx.notify();
                return true;
            }
            return false;
        }
        // The key that meets a stale offer shows why it ended; the next one dismisses that.
        if self.expire() {
            cx.notify();
            return true;
        }
        if event.is_held || matches!(self.edit, Edit::Saving) {
            return true;
        }
        let stroke = &event.keystroke;
        if stroke.key == "escape" || matches!(self.edit, Edit::Error(_)) {
            self.cancel();
        } else if matches!(self.edit, Edit::Conflict { .. } | Edit::ResetAll { .. }) {
            if stroke.key == "enter" {
                self.confirm(cx);
            }
        } else if !modifier_key(&stroke.key) {
            self.record(event, window, cx);
        }
        cx.notify();
        true
    }

    fn record(&mut self, event: &KeyDownEvent, window: &Window, cx: &mut Context<Self>) {
        let Edit::Recording { action, seen } = std::mem::take(&mut self.edit) else {
            return;
        };
        let snapshot = self.snapshot();
        if snapshot.as_ref() != Ok(&seen) {
            self.failure(snapshot.err().unwrap_or(Refusal::Changed));
            return;
        }
        // AltGr and a dead key's second press type a character: no key table entry runs from one, so none is written.
        if event.prefer_character_input {
            self.failure(Refusal::Chord(Chord::Unwritable));
            return;
        }
        let press = &event.keystroke;
        let held = window.modifiers();
        let mask = modifiers(held) | modifiers(press.modifiers);
        self.sheet
            .look_up(&press.key, press.us_key.as_deref(), mask);
        let facts = &self.sheet.bindings.facts;
        let keys = &facts.keys;
        let preset = &self.sheet.preset;
        let verdicts = facts.current_verdicts(preset).unwrap_or_default();
        let inputs = event_inputs(event, held);
        // The key table answers as this window reads the press: a mirrored window runs the other arrow's action.
        let read = read_inputs(event, held, window.layout_mirrored());
        let (chord, stroke) = keys.chord_read(preset, inputs, read, &action, verdicts);
        let Some(stroke) = stroke else {
            self.failure(Refusal::Chord(chord));
            return;
        };
        if chord == Chord::Same {
            self.cancel();
            return;
        }
        let owner = match chord {
            Chord::Preset(from, _) => Some(self.sheet.name_for(from)),
            Chord::User(i) => Some(self.sheet.name_for(&keys.bindings[i].row_id())),
            _ => None,
        };
        // The key as its table holds it, else the one character it typed. A letter's key answers under Caps Lock too,
        // where a preset may give the other case to another action; the character names this case alone.
        let typed = inputs
            .iter()
            .flatten()
            .find_map(|input| Stroke::typed(*input));
        let moved = self.sheet.rebind_index(&action);
        let mut planned = Err(Refusal::Chord(Chord::Unwritable));
        for stroke in std::iter::once(stroke.clone()).chain(typed) {
            planned = keys
                .add_key(&stroke, &action, &chord)
                .and_then(|mut change| {
                    change
                        .drop
                        .extend(moved.filter(|old| !change.drop.contains(old)));
                    // Nothing is offered or written until the planned file is shown to leave working shortcuts only.
                    let holds = self.holds(&seen, &change, window, cx)?;
                    holds
                        .then_some(change)
                        .ok_or(Refusal::Chord(Chord::Unwritable))
                });
            if planned.is_ok() {
                break;
            }
        }
        let change = match planned {
            Ok(change) => change,
            Err(error) => {
                self.failure(error);
                return;
            }
        };
        let Some(owner) = owner else {
            self.save(seen, change, cx);
            return;
        };
        let chord = self
            .sheet
            .keyboard
            .as_ref()
            .zip(self.sheet.chord)
            .map(|(board, cap)| board.chord(mask, cap))
            .unwrap_or_else(|| {
                let mut words = flea::ui_logic_settings_pages::sheet_keyboard::held_words(mask);
                words.push(&stroke.key);
                words.join(" + ")
            });
        self.edit = Edit::Conflict {
            owner,
            action,
            chord,
            seen,
            change,
            epoch: self.sheet.bindings.epoch,
        };
    }
}
