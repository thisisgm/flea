//! Expose a single-line Entry to AccessKit. The platform's text interface is
//! backed by TextRun children, not the string value of a TextInput alone.
use crate::path::entry::{Entry, Kind};
use gpui::{
    accesskit::{Action, ActionData, Node, NodeId, TextPosition, TextSelection},
    prelude::*,
    Context, Div, Entity, EntityInputHandler, Role, Stateful,
};
use std::{cell::Cell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub(crate) struct Request {
    generation: u64,
    revision: u64,
    selection: Option<TextSelection>,
}

impl Request {
    pub(crate) fn selecting(self) -> bool {
        self.selection.is_some()
    }
    /// A frame's actions must never follow focus to a different editor, or
    /// overwrite a newer draft or a live input method composition.
    pub(crate) fn apply(self, entry: &mut Entry) -> bool {
        if entry.session() != Some(self.generation)
            || self.revision != entry.revision
            || entry.kind == Kind::Private
            || entry.marked.is_some()
        {
            return false;
        }
        if let Some(selection) = self.selection {
            let byte = |position: TextPosition| {
                entry
                    .text
                    .char_indices()
                    .map(|(offset, _)| offset)
                    .chain([entry.text.len()])
                    .nth(position.character_index)
            };
            let (Some(anchor), Some(focus)) = (byte(selection.anchor), byte(selection.focus))
            else {
                return false;
            };
            entry.move_to(anchor);
            entry.select_to(focus);
        }
        true
    }
}

fn run(text: String) -> Node {
    let mut run = Node::new(Role::TextRun);
    let mut words = text.unicode_word_indices().map(|(byte, _)| byte).peekable();
    let mut starts = Vec::new();
    let mut lengths = Vec::new();
    for (byte, ch) in text.char_indices() {
        if words.peek() == Some(&byte) {
            if let Ok(index) = u8::try_from(lengths.len()) {
                starts.push(index);
            }
            words.next();
        }
        lengths.push(ch.len_utf8() as u8);
    }
    run.set_character_lengths(lengths);
    run.set_word_starts(starts);
    run.set_value(text);
    run
}

fn selection(entry: &Entry, node: NodeId) -> TextSelection {
    let position = |offset| TextPosition {
        node,
        character_index: entry.text[..offset].chars().count(),
    };
    TextSelection {
        anchor: position(if entry.reversed {
            entry.selected.end
        } else {
            entry.selected.start
        }),
        focus: position(entry.cursor()),
    }
}

/// Bind the actual painted entry. The host's normal platform input handler
/// remains responsible for validating focus and publishing edits.
pub(crate) fn bind<T: EntityInputHandler>(
    field: Stateful<Div>,
    entry: &Entry,
    owner: &Entity<T>,
    apply: fn(&mut T, Request, &mut Context<T>) -> bool,
) -> Stateful<Div> {
    if entry.kind == Kind::Private {
        return field.role(Role::PasswordInput);
    }
    let field = field.role(Role::TextInput);
    let Some(generation) = entry.session() else {
        return field;
    };
    let request = Request {
        generation,
        revision: entry.revision,
        selection: None,
    };
    let composing = entry.marked.is_some();
    let text = entry.text.clone();
    let mut caret = selection(entry, NodeId(0));
    let id = Rc::new(Cell::new(None));
    let rendered_id = id.clone();
    let mut field = field.a11y_synthetic_children(move |builder| {
        let child = builder.synthetic_node_id(("entry", generation));
        let mut line = run(text);
        if let Some(bounds) = builder.parent_node().bounds() {
            line.set_bounds(bounds);
        }
        if builder.push_child(child, line) {
            rendered_id.set(Some(child));
            caret.anchor.node = child;
            caret.focus.node = child;
            let parent = builder.parent_node();
            parent.set_text_selection(caret);
            if composing {
                parent.set_read_only();
            }
        }
    });
    if composing {
        return field;
    }
    let length = entry.text.encode_utf16().count();
    for action in [
        Action::SetTextSelection,
        Action::SetValue,
        Action::ReplaceSelectedText,
    ] {
        let id = id.clone();
        let owner = owner.downgrade();
        field = field.on_a11y_action(action, move |data, window, cx| {
            let mut request = request;
            let text = match (action, data) {
                (Action::SetTextSelection, Some(ActionData::SetTextSelection(sel)))
                    if Some(sel.anchor.node) == id.get() && sel.focus.node == sel.anchor.node =>
                {
                    request.selection = Some(*sel);
                    None
                }
                (
                    Action::SetValue | Action::ReplaceSelectedText,
                    Some(ActionData::Value(value)),
                ) => Some(value),
                _ => return,
            };
            let _ = owner.update(cx, |view, cx| {
                if view.selected_text_range(false, window, cx).is_none()
                    || !apply(view, request, cx)
                {
                    return;
                }
                if let Some(text) = text {
                    let range = (action == Action::SetValue).then_some(0..length);
                    view.replace_text_in_range(range, text, window, cx);
                } else {
                    if let Some(focus) = window.focused(cx) {
                        window.notify_text_selection_changed(&focus);
                    }
                    cx.notify();
                }
            });
        });
    }
    field
}

#[cfg(test)]
pub(crate) mod tests;
