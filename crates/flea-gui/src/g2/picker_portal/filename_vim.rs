//! Vim editing in Save As's name while the Vim key preset is on: Insert types as every field does, Normal reads keys as commands.
use super::filename::{FieldKey, Filename};
use super::text::EntryHost;
use crate::path::entry::Entry;
use gpui::{Context, KeyDownEvent};
use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Insert,
    Normal,
    /// d or c, waiting for the motion that says how much.
    Pending(char),
}

#[derive(Default)]
pub(super) struct Vim {
    on: bool,
    mode: Mode,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Word,
    Mark,
}

impl Vim {
    /// Follows the key preset; leaving Vim leaves its commands too.
    pub(super) fn follow(&mut self, on: bool) {
        self.on = on;
        if !on {
            self.insert();
        }
    }

    pub(super) fn insert(&mut self) {
        self.mode = Mode::Insert;
    }

    /// Whether keys type while the preset is on, so Escape names Normal mode and not the dialog.
    pub(super) fn inserting(&self) -> bool {
        self.on && self.mode == Mode::Insert
    }

    /// The character Normal mode's caret stands on, empty on an empty line; None while keys type.
    pub(super) fn caret(&self, entry: &Entry) -> Option<Range<usize>> {
        (self.mode != Mode::Insert).then(|| {
            let at = on_character(entry, entry.cursor());
            at..entry.next(at)
        })
    }

    // One Normal mode command; a key that names none only drops a waiting operator.
    fn command(&mut self, entry: &mut Entry, operator: Option<char>, command: char) {
        let at = on_character(entry, entry.cursor());
        let end = entry.text.len();
        // A selection, from the pointer or Ctrl+A, is what the next delete or change takes.
        let picked = (!entry.selected.is_empty()).then(|| entry.selected.clone());
        let (range, change) = match (operator, command) {
            (Some(operator), _) => {
                let range = if command == operator {
                    Some(0..end)
                } else {
                    span(entry, at, operator, command)
                };
                let Some(range) = range else { return };
                (range, operator == 'c')
            }
            (None, 'd' | 'c') if picked.is_none() => {
                self.mode = Mode::Pending(command);
                return;
            }
            (None, 'x' | 'X' | 'd' | 's' | 'c') if picked.is_some() => {
                (picked.unwrap_or_default(), matches!(command, 's' | 'c'))
            }
            (None, 'x' | 's') => (at..entry.next(at), command == 's'),
            (None, 'X') => (entry.previous(at)..at, false),
            (None, 'D' | 'C') => (at..end, command == 'C'),
            (None, 'S') => (0..end, true),
            (None, 'i' | 'a' | 'I' | 'A') => {
                entry.move_to(match command {
                    'i' => at,
                    'a' => entry.next(at),
                    'I' => first_character(&entry.text),
                    _ => end,
                });
                return self.insert();
            }
            (None, 'u') => {
                entry.undo();
                return settle(entry);
            }
            (None, _) => {
                if let Some(to) = motion(entry, at, command) {
                    entry.move_to(on_character(entry, to));
                }
                return;
            }
        };
        if !range.is_empty() {
            entry.replace(Some(range), "");
        }
        if change {
            self.insert();
        } else {
            settle(entry);
        }
    }
}

impl Filename {
    // What an editing key did: only a changed line reaches the dialog.
    pub(super) fn edited_since(&mut self, before: &str, cx: &mut Context<Self>) -> FieldKey {
        if self.entry.text == before {
            cx.notify();
            return FieldKey::Moved;
        }
        self.changed(cx);
        FieldKey::Edited(self.entry.text.clone())
    }

    /// What Vim makes of a key; None leaves it to the field's own keys and the dialog's.
    pub(super) fn vim_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> Option<FieldKey> {
        if !self.vim.on {
            return None;
        }
        let key = event.keystroke.key.as_str();
        let held = event.keystroke.modifiers;
        let chorded = !event.prefer_character_input
            && (held.control || held.alt || held.platform || held.function);
        let mode = self.vim.mode;
        if key == "escape" && !chorded && mode != Mode::Normal {
            if mode == Mode::Insert {
                let at = self.entry.previous(self.entry.cursor());
                self.entry.move_to(at);
            }
            self.vim.mode = Mode::Normal;
            cx.notify();
            return Some(FieldKey::Moved);
        }
        let operator = match mode {
            Mode::Insert => return None,
            Mode::Normal => None,
            Mode::Pending(operator) => Some(operator),
        };
        // Any key answers a waiting operator, the dialog's own keys included.
        self.vim.mode = Mode::Normal;
        let before = self.entry.text.clone();
        if chorded {
            if key != "r" || !held.control || held.shift || held.alt || held.platform {
                return None;
            }
            self.entry.redo();
            settle(&mut self.entry);
        } else {
            let command = command_of(event)?;
            self.vim.command(&mut self.entry, operator, command);
        }
        Some(self.edited_since(&before, cx))
    }
}

// The command a key names; None for a key that is no character, such as Enter, Tab or Shift+Left.
fn command_of(event: &KeyDownEvent) -> Option<char> {
    let stroke = &event.keystroke;
    let shift = stroke.modifiers.shift;
    let one = |text: &str| {
        let mut chars = text.chars();
        chars.next().filter(|_| chars.next().is_none())
    };
    match stroke.key.as_str() {
        "enter" | "tab" | "escape" => None,
        "left" | "right" | "home" | "end" if shift => None,
        "left" | "backspace" => Some('h'),
        "right" | "space" => Some('l'),
        "home" => Some('0'),
        "end" => Some('$'),
        "delete" => Some('x'),
        // On a non-Latin layout the key's Latin name stands in for the letter it prints.
        key => {
            let typed = stroke.key_char.as_deref().and_then(one);
            let named = one(key).map(|ch| if shift { ch.to_ascii_uppercase() } else { ch });
            typed.filter(char::is_ascii).or(named).or(typed)
        }
    }
}

// The caret of Normal mode stands on a character, so the end of the line is its last one.
fn on_character(entry: &Entry, at: usize) -> usize {
    at.min(entry.previous(entry.text.len()))
}

fn settle(entry: &mut Entry) {
    entry.move_to(on_character(entry, entry.selected.start));
}

fn first_character(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

// Where a motion lands; e names the last character of a word, every other one the caret's new place.
fn motion(entry: &Entry, at: usize, command: char) -> Option<usize> {
    let text = &entry.text;
    Some(match command {
        'h' => entry.previous(at),
        'l' => entry.next(at),
        '0' => 0,
        '^' => first_character(text),
        '$' => text.len(),
        'b' => word_back(entry, at),
        'w' => {
            let mut to = at;
            if class(entry, at) != Some(Class::Blank) {
                to = run_end(entry, at);
            }
            blanks_end(entry, to)
        }
        'e' => word_last(entry, at),
        _ => return None,
    })
}

// What an operator takes with a motion, as in Vim: cw on a word stops at its end, and b at the start of the line fails.
fn span(entry: &Entry, at: usize, operator: char, command: char) -> Option<Range<usize>> {
    let to = match command {
        'w' if operator == 'c' && class(entry, at) != Some(Class::Blank) => run_end(entry, at),
        'e' => entry.next(word_last(entry, at)),
        'b' if at == 0 => return None,
        _ => motion(entry, at, command)?,
    };
    Some(at.min(to)..at.max(to))
}

fn class(entry: &Entry, at: usize) -> Option<Class> {
    entry.text[at..].chars().next().map(|ch| {
        if ch.is_whitespace() {
            Class::Blank
        } else if ch.is_alphanumeric() || ch == '_' {
            Class::Word
        } else {
            Class::Mark
        }
    })
}

fn run_end(entry: &Entry, mut at: usize) -> usize {
    let kind = class(entry, at);
    while kind.is_some() && class(entry, at) == kind {
        at = entry.next(at);
    }
    at
}

fn blanks_end(entry: &Entry, at: usize) -> usize {
    if class(entry, at) == Some(Class::Blank) {
        run_end(entry, at)
    } else {
        at
    }
}

fn word_last(entry: &Entry, at: usize) -> usize {
    let start = blanks_end(entry, entry.next(at));
    entry.previous(run_end(entry, start))
}

fn word_back(entry: &Entry, at: usize) -> usize {
    let mut at = entry.previous(at);
    while at > 0 && class(entry, at) == Some(Class::Blank) {
        at = entry.previous(at);
    }
    while at > 0 && class(entry, entry.previous(at)) == class(entry, at) {
        at = entry.previous(at);
    }
    at
}
