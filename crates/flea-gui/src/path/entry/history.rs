//! A line's undo and redo: whole lines with their selection, bounded, and never a password's.
use super::{Entry, Kind};
use std::ops::Range;

const LIMIT: usize = 64;

pub(super) struct Step {
    text: String,
    selected: Range<usize>,
    reversed: bool,
}

/// Undo and redo together never hold more than LIMIT steps: a step only moves between them.
#[derive(Default)]
pub(super) struct History {
    pub(super) undo: Vec<Step>,
    redo: Vec<Step>,
    /// The revision that took a composition's text out; any later change moves the line past it.
    erased: Option<u64>,
}

impl Entry {
    /// Saves the line an edit is about to change; whatever was undone before it can no longer be redone.
    pub(super) fn remember(&mut self) {
        // A composition is one edit; only its first preedit saves the preceding line.
        let composing = self.marked.is_some() || self.history.erased.take() == Some(self.revision);
        if self.kind == Kind::Private || composing {
            return;
        }
        self.history.redo.clear();
        if self.history.undo.len() == LIMIT {
            self.history.undo.remove(0);
        }
        self.history.undo.push(Step {
            text: self.text.clone(),
            selected: self.selected.clone(),
            reversed: self.reversed,
        });
    }

    /// Wayland takes the marked text out before every update and commit, so what comes next still belongs to the composition.
    pub(super) fn composition_erased(&mut self) {
        let unchanged = self
            .history
            .undo
            .last()
            .is_some_and(|step| step.text == self.text && step.selected == self.selected);
        if unchanged {
            // The line is back where it began; an update that follows saves the same step again.
            self.history.undo.pop();
        } else {
            self.history.erased = Some(self.revision);
        }
    }

    /// A key press or a menu row is the user's own: a composition erased before it is over.
    pub fn end_composition(&mut self) {
        self.history.erased = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.history.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.history.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.step(false);
    }

    pub fn redo(&mut self) {
        self.step(true);
    }

    fn step(&mut self, forward: bool) {
        if self.kind == Kind::Private || self.marked.is_some() {
            return;
        }
        self.end_composition();
        let History { undo, redo, .. } = &mut self.history;
        let (from, to) = if forward { (redo, undo) } else { (undo, redo) };
        let Some(step) = from.pop() else {
            return;
        };
        to.push(Step {
            text: std::mem::replace(&mut self.text, step.text),
            selected: std::mem::replace(&mut self.selected, step.selected),
            reversed: std::mem::replace(&mut self.reversed, step.reversed),
        });
        self.revision += 1;
    }

    /// Ctrl+Z undoes, Ctrl+Shift+Z and Ctrl+Y redo, Super read as Control; true when the chord is one of them, even with nothing left to step to.
    pub fn undo_key(&mut self, key: &str, held: gpui::Modifiers) -> bool {
        if !(held.control || held.platform)
            || held.alt
            || held.function
            || self.kind == Kind::Private
            || self.marked.is_some()
        {
            return false;
        }
        match key {
            "z" => self.step(held.shift),
            "y" if !held.shift => self.step(true),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
