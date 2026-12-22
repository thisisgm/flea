//! Expose a single-line Entry to AccessKit. The platform's text interface is
//! backed by TextRun children, not the string value of a TextInput alone.
use crate::path::entry::{Entry, Kind};
use gpui::{
    accesskit::{Action, ActionData, Node, NodeId, TextPosition, TextSelection},
    prelude::*,
    App, Context, Div, Entity, EntityInputHandler, Role, Stateful, Window,
};
use std::{cell::OnceCell, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy)]
pub(crate) struct Request {
    generation: u64,
    revision: u64,
    /// The anchor and focus, as character indices into the whole line.
    selection: Option<(usize, usize)>,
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
        if let Some((anchor, focus)) = self.selection {
            let byte = |index: usize| {
                entry
                    .text
                    .char_indices()
                    .map(|(offset, _)| offset)
                    .chain([entry.text.len()])
                    .nth(index)
            };
            let (Some(anchor), Some(focus)) = (byte(anchor), byte(focus)) else {
                return false;
            };
            entry.move_to(anchor);
            entry.select_to(focus);
        }
        true
    }
}

/// The consumer looks words up with a `u8` index into one run, so a longer
/// line is a chain of linked runs whose every index fits.
const RUN: usize = u8::MAX as usize;

/// One run's node, the line index of its first character, and its length.
#[derive(Clone, Copy)]
struct Span {
    node: NodeId,
    start: usize,
    len: usize,
}

/// Filled once the runs are in the tree; a request names one of them.
type Spans = Rc<OnceCell<Vec<Span>>>;
type Listener = Rc<dyn Fn(Action, Option<&ActionData>, &mut Window, &mut App)>;

fn runs(text: &str, id: impl Fn(usize) -> NodeId) -> Vec<(Span, Node)> {
    // Words come from the whole line, so a run boundary never starts one.
    let mut words = text.unicode_word_indices().map(|(byte, _)| byte).peekable();
    let mut chars = text.char_indices().peekable();
    let mut runs = Vec::new();
    loop {
        let from = chars.peek().map_or(text.len(), |&(byte, _)| byte);
        let mut starts = Vec::new();
        let mut lengths = Vec::new();
        for (byte, ch) in chars.by_ref().take(RUN) {
            if words.next_if_eq(&byte).is_some() {
                starts.push(lengths.len() as u8);
            }
            lengths.push(ch.len_utf8() as u8);
        }
        let to = chars.peek().map(|&(byte, _)| byte);
        let index = runs.len();
        let span = Span {
            node: id(index),
            start: index * RUN,
            len: lengths.len(),
        };
        let mut run = Node::new(Role::TextRun);
        run.set_value(&text[from..to.unwrap_or(text.len())]);
        run.set_character_lengths(lengths);
        run.set_word_starts(starts);
        if index > 0 {
            run.set_previous_on_line(id(index - 1));
        }
        if to.is_some() {
            run.set_next_on_line(id(index + 1));
        }
        runs.push((span, run));
        if to.is_none() {
            return runs;
        }
    }
}

/// The line index a run-local position names, None outside this line's runs.
fn line_index(spans: &[Span], at: TextPosition) -> Option<usize> {
    let span = spans.iter().find(|span| span.node == at.node)?;
    (at.character_index <= span.len).then_some(span.start + at.character_index)
}

fn run_position(spans: &[Span], index: usize) -> Option<TextPosition> {
    let span = spans.iter().rfind(|span| span.start <= index)?;
    Some(TextPosition {
        node: span.node,
        character_index: index - span.start,
    })
}

/// The selection's anchor and focus as character indices into the line.
fn selection(entry: &Entry) -> (usize, usize) {
    let index = |offset| entry.text[..offset].chars().count();
    let anchor = if entry.reversed {
        entry.selected.end
    } else {
        entry.selected.start
    };
    (index(anchor), index(entry.cursor()))
}

/// Bind the actual painted entry. The host's normal platform input handler
/// remains responsible for validating focus and publishing edits. GPUI sends a
/// queued action to whatever `field`'s id names now, and a string edit carries no
/// run, so that id must include `entry.generation`.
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
    let (anchor, focus) = selection(entry);
    let spans = Spans::default();
    let rendered = spans.clone();
    let mut field = field.a11y_synthetic_children(move |builder| {
        let bounds = builder.parent_node().bounds();
        let line = runs(&text, |index| {
            builder.synthetic_node_id(("entry", generation, index))
        });
        let mut spans = Vec::with_capacity(line.len());
        for (span, mut run) in line {
            // Runs carry no glyph positions, so only the first answers a hit test.
            if let Some(bounds) = bounds.filter(|_| span.start == 0) {
                run.set_bounds(bounds);
            }
            if !builder.push_child(span.node, run) {
                return;
            }
            spans.push(span);
        }
        let parent = builder.parent_node();
        if let (Some(anchor), Some(focus)) =
            (run_position(&spans, anchor), run_position(&spans, focus))
        {
            parent.set_text_selection(TextSelection { anchor, focus });
        }
        if composing {
            parent.set_read_only();
        }
        let _ = rendered.set(spans);
    });
    if composing {
        return field;
    }
    let length = entry.text.encode_utf16().count();
    let owner = owner.downgrade();
    let painted = spans.clone();
    let respond: Listener = Rc::new(move |action, data, window, cx| {
        let mut request = request;
        let text = match (action, data) {
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(range))) => {
                let index = |at| line_index(painted.get()?, at);
                let (Some(anchor), Some(focus)) = (index(range.anchor), index(range.focus)) else {
                    return;
                };
                request.selection = Some((anchor, focus));
                None
            }
            (Action::SetValue | Action::ReplaceSelectedText, Some(ActionData::Value(value))) => {
                Some(value)
            }
            _ => return,
        };
        let _ = owner.update(cx, |view, cx| {
            if view.selected_text_range(false, window, cx).is_none() || !apply(view, request, cx) {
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
    #[cfg(test)]
    tests::listen(&spans, &respond);
    for action in [
        Action::SetTextSelection,
        Action::SetValue,
        Action::ReplaceSelectedText,
    ] {
        let respond = respond.clone();
        field = field.on_a11y_action(action, move |data, window, cx| {
            respond(action, data, window, cx);
        });
    }
    field
}

#[cfg(test)]
mod long_line_tests;
#[cfg(test)]
pub(crate) mod tests;
