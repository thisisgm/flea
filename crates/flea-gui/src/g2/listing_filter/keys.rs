//! The query line's keys: a printable character types before the key table is read, so j and k never leave the line.
use super::filter::LineKey;
use crate::window::input::{event_input, paste_input, printable};
use flea::keys::{self, Context, Frontend, Input, Match};
use gpui::{KeyDownEvent, Modifiers};

// ui/js/Focus.js LEAVES_LINE and the pane's own moves: under a filter each one steps through the drawn rows.
pub(crate) const MOVES: [&str; 6] = [
    "cursorDown",
    "cursorUp",
    "cursorFirst",
    "cursorLast",
    "pageDown",
    "pageUp",
];

// ui/js/Focus.js LEAVES_LINE: the cursor and vertical-extend keys commit the line and then act on the list.
const LEAVES_LINE: [&str; 8] = [
    "cursorDown",
    "cursorUp",
    "cursorFirst",
    "cursorLast",
    "pageDown",
    "pageUp",
    "extendDown",
    "extendUp",
];

/// A key the line owns, read through the generated key table for the listing; Paste asks the caller for the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Classified<'a> {
    Paste,
    Key(LineKey<'a>),
}

pub fn classify<'a>(preset: &str, event: &'a KeyDownEvent, held: Modifiers) -> Classified<'a> {
    classify_input(preset, event_input(event, held))
}

pub fn classify_for_entry<'a>(
    preset: &str,
    event: &'a KeyDownEvent,
    held: Modifiers,
    has_text_selection: bool,
) -> Classified<'a> {
    classify_input_for_entry(preset, event_input(event, held), has_text_selection)
}

pub fn classify_input<'a>(preset: &str, input: Input<'a>) -> Classified<'a> {
    classify_with(preset, input, None)
}

pub fn classify_input_for_entry<'a>(
    preset: &str,
    input: Input<'a>,
    has_text_selection: bool,
) -> Classified<'a> {
    classify_with(preset, input, Some(has_text_selection))
}

fn classify_with<'a>(
    preset: &str,
    input: Input<'a>,
    text_selection: Option<bool>,
) -> Classified<'a> {
    if paste_input(input) {
        return Classified::Paste;
    }
    let chorded = input.modifiers & (keys::CONTROL | keys::ALT | keys::SUPER) != 0;
    let plain = input.modifiers & keys::MODIFIER_MASK == 0;
    let named = |name: &str| plain && input.key.eq_ignore_ascii_case(name);
    let key = match () {
        // The key table binds Tab only outside the listing; on the query line it is consumed, the scope's key once the recursive producer joins.
        _ if named("tab") => LineKey::Tab,
        _ if named("return") => LineKey::Enter,
        // Shift+Enter commits the line as Enter does, and the caller opens no row.
        _ if input.modifiers & keys::MODIFIER_MASK == keys::SHIFT
            && input.key.eq_ignore_ascii_case("return") =>
        {
            LineKey::Accept
        }
        _ if named("escape") => LineKey::Escape,
        _ if named("backspace") => LineKey::Backspace,
        _ if !chorded && printable(input.text) => LineKey::Text(input.text),
        _ => match keys::lookup(preset, Context::Listing, Frontend::Gui, input) {
            Match::Action("selectAll") => LineKey::SelectAll,
            Match::Action("escape") => LineKey::Escape,
            Match::Action(action) if LEAVES_LINE.contains(&action) => LineKey::Leaves,
            Match::Action("copyPath") if text_selection.is_some() => LineKey::Leaves,
            // Chorded copy/cut without query text selected commits the filter and acts on the filtered list.
            Match::Action("copy" | "cut") if chorded && text_selection == Some(false) => {
                LineKey::Leaves
            }
            _ => LineKey::Other,
        },
    };
    Classified::Key(key)
}
