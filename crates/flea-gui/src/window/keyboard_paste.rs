//! Clipboard paste, printable-character, and pointer helpers for keyboard dispatch.
use super::{event_input, modifiers};
use flea::keys::{self, Input};
use gpui::{KeyDownEvent, MouseButton, MouseDownEvent};

pub fn pointer(
    place: &str,
    row: &str,
    event: &MouseDownEvent,
) -> Option<&'static keys::PointerBinding> {
    let button = match event.button {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
        MouseButton::Navigate(gpui::NavigationDirection::Back) => "back",
        MouseButton::Navigate(gpui::NavigationDirection::Forward) => "forward",
    };
    keys::pointer(
        place,
        row,
        button,
        modifiers(event.modifiers),
        u8::try_from(event.click_count).ok()?,
    )
}

pub fn printable(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first >= ' ' && first != '\u{7f}' && first.len_utf16() == 1)
        && chars.next().is_none()
}

pub fn paste_key(event: &KeyDownEvent) -> bool {
    paste_input(event_input(event, event.keystroke.modifiers))
}

pub fn paste_input(input: Input<'_>) -> bool {
    const CONTROL_SHIFT: u8 = keys::CONTROL | keys::SHIFT;
    let mask = input.modifiers & keys::MODIFIER_MASK;
    (matches!(mask, keys::CONTROL | CONTROL_SHIFT | keys::SUPER)
        && input.key.eq_ignore_ascii_case("v"))
        || (mask == keys::SHIFT && input.key.eq_ignore_ascii_case("insert"))
}

pub fn clean_paste(text: &str) -> String {
    text.split(['\r', '\n'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|value| *value >= ' ' && *value != '\u{7f}')
        .collect()
}

pub(crate) fn clean_dialog_paste(text: &str) -> String {
    let mut text = clean_paste(text);
    text.retain(|ch| !ch.is_control());
    text
}

pub(crate) fn read_dialog_paste(cx: &gpui::App) -> Option<String> {
    cx.read_clipboard(gpui::ClipboardKind::Standard)
        .and_then(|item| item.text())
        .map(|text| clean_dialog_paste(&text))
        .filter(|text| !text.is_empty())
}

pub fn paste_into(text: &str, type_text: impl FnOnce(&str)) -> bool {
    let text = clean_paste(text);
    if !text.is_empty() {
        type_text(&text);
    }
    true
}
