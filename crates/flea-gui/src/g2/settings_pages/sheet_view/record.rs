//! A recording owns the exact file version it started from, even across watcher notifications.
use super::{Request, SheetView};
use crate::window::input::{event_inputs, modifiers};
use flea::keys::user::{
    write::{self, Change, Seen},
    Chord, Refusal,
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
        let change = action.map_or_else(|| keys.reset_all(), |action| keys.reset_action(action));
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

    pub(super) fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Edit::Conflict { seen, change, .. } | Edit::ResetAll { seen, change, .. } =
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
        } else if !matches!(
            stroke.key.as_str(),
            "control" | "shift" | "alt" | "platform"
        ) {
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
        let press = &event.keystroke;
        let held = window.modifiers();
        let mask = modifiers(held) | modifiers(press.modifiers);
        self.sheet
            .look_up(&press.key, press.us_key.as_deref(), mask);
        let facts = &self.sheet.bindings.facts;
        let keys = &facts.keys;
        let preset = &self.sheet.preset;
        let verdicts = facts.current_verdicts(preset).unwrap_or_default();
        let (chord, stroke) = keys.chord(preset, event_inputs(event, held), &action, verdicts);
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
            Chord::User(i) => {
                let entry = &keys.bindings[i];
                Some(
                    entry
                        .path
                        .clone()
                        .unwrap_or_else(|| self.sheet.name_for(&entry.action)),
                )
            }
            _ => None,
        };
        match keys.add_key(&stroke, &action, &chord) {
            Ok(mut change) => {
                if let Some(old) = self.sheet.rebind_index(&action) {
                    change.drop.push(old);
                }
                if let Some(owner) = owner {
                    let chord = self
                        .sheet
                        .keyboard
                        .as_ref()
                        .zip(self.sheet.chord)
                        .map(|(board, cap)| board.chord(mask, cap))
                        .unwrap_or_else(|| {
                            let mut words =
                                flea::ui_logic_settings_pages::sheet_keyboard::held_words(mask);
                            words.push(&stroke.key);
                            words.join(" + ")
                        });
                    self.edit = Edit::Conflict {
                        owner,
                        action,
                        chord,
                        seen,
                        change,
                    };
                } else {
                    self.save(seen, change, cx);
                }
            }
            Err(error) => self.failure(error),
        }
    }
}
