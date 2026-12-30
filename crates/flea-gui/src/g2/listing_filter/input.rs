//! The filter's mounted platform adapter: the shared query input routed to this pane's filter.
use crate::{
    path::entry::Entry,
    state::Shell,
    strips::query_input::{self, move_caret, CANDIDATE_KEYS},
};
use gpui::{Context, Window};
use std::{cell::RefCell, rc::Rc};

pub enum FilterRoute {}

pub type FilterInput = query_input::QueryInput<FilterRoute>;

impl query_input::Route for FilterRoute {
    type Owner = Shell;

    fn focused(shell: &Shell, side: usize, window: &Window, cx: &gpui::App) -> bool {
        shell.focus_side == side && shell.focus.is_focused(window) && !shell.input_blocked(cx)
    }
    fn owns(shell: &Shell, side: usize, entry: &Rc<RefCell<Entry>>) -> bool {
        shell.panes[side].as_ref().is_some_and(|host| {
            host.filter.owner.typing()
                && !host.search.owner.active()
                && Rc::ptr_eq(&host.filter.owner.entry, entry)
        })
    }

    fn commit(
        shell: &mut Shell,
        side: usize,
        generation: u64,
        _: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        shell.filter_update(
            side,
            |filter, pane| filter.commit_query(generation, pane),
            cx,
        );
    }

    fn redraw(shell: &mut Shell, side: usize, cx: &mut Context<Shell>) {
        shell.filter_update(side, |_, _| None, cx);
    }
}

enum EntryOutcome {
    Ignored,
    Consumed,
    Redraw,
    Commit(u64),
}

fn edit_query_entry(
    entry: &mut Entry,
    event: &gpui::KeyDownEvent,
    cx: &mut Context<Shell>,
) -> EntryOutcome {
    let key = event.keystroke.key.as_str();
    if entry.marked.is_some() {
        return if CANDIDATE_KEYS.contains(&key) {
            EntryOutcome::Consumed
        } else {
            EntryOutcome::Ignored
        };
    }
    let held = event.keystroke.modifiers;
    if entry.control_move(key, held) {
        return EntryOutcome::Redraw;
    }
    if entry.control_erase(key, held) {
        return EntryOutcome::Commit(entry.generation);
    }
    let command = held.control || held.platform;
    if command && !held.alt && !held.shift && matches!(key, "c" | "x") {
        if let Some(text) = entry.copyable().map(str::to_owned) {
            cx.write_clipboard(
                gpui::ClipboardKind::Standard,
                gpui::ClipboardItem::new_string(text),
            );
            if key == "x" {
                entry.replace(None, "");
                return EntryOutcome::Commit(entry.generation);
            }
            return EntryOutcome::Consumed;
        }
        return if event.is_held {
            EntryOutcome::Consumed
        } else {
            EntryOutcome::Ignored
        };
    }
    if held.control || held.alt || held.platform {
        return EntryOutcome::Ignored;
    }
    match key {
        "left" | "right" => {
            move_caret(entry, key, held.shift);
            EntryOutcome::Redraw
        }
        "delete" => {
            entry.erase(true);
            EntryOutcome::Commit(entry.generation)
        }
        _ => EntryOutcome::Ignored,
    }
}

impl Shell {
    /// Candidate arrows stay with the IME; ordinary horizontal movement edits this entry.
    pub(crate) fn filter_entry_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        self.query_entry_key(false, event, cx)
    }

    pub(crate) fn jump_entry_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        self.query_entry_key(true, event, cx)
    }

    fn query_entry_key(
        &mut self,
        jump: bool,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = self.focus_side;
        let Some(entry) = self.panes[side].as_ref().map(|host| {
            Rc::clone(if jump {
                &host.jump.owner.entry
            } else {
                &host.filter.owner.entry
            })
        }) else {
            return false;
        };
        let outcome = edit_query_entry(&mut entry.borrow_mut(), event, cx);
        match outcome {
            EntryOutcome::Ignored => false,
            EntryOutcome::Consumed => true,
            EntryOutcome::Redraw => {
                if jump {
                    self.jump_update(side, |_, _| None, cx);
                } else {
                    self.filter_update(side, |_, _| None, cx);
                }
                true
            }
            EntryOutcome::Commit(gen_id) => {
                if jump {
                    self.jump_update(side, |j, pane| j.commit_query(gen_id, pane), cx);
                } else {
                    self.filter_update(side, |f, pane| f.commit_query(gen_id, pane), cx);
                }
                true
            }
        }
    }
}
