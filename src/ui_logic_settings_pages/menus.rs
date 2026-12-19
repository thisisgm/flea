//! The seven optional menu switches and the keyboard-hints preference.
use super::{
    rows::{Kind, Master, Role, Row},
    Text,
};
use crate::ui_logic_context_menus::rows::{canonical_hidden_id, is_hidden};
use crate::ui_logic_custom_actions::rows::ID as ACTIONS;

pub use crate::ui_logic_context_menus::inventory::SHIPPED_HIDDEN;

const SWITCHES: &[(&[&str], &str, &str)] = &[
    (&["delete"], "settings.menus.delete", "trash"),
    (
        &["openTerminal"],
        "settings.menus.open_terminal",
        "terminal",
    ),
    (&["openAgent"], "settings.menus.open_agent", "bot"),
    (
        &["run", "openAsText"],
        "settings.menus.run_and_text",
        "play",
    ),
    (
        &["moveto", "copyto"],
        "settings.menus.move_and_copy",
        "folder-plus",
    ),
    (
        &["copyAs", "pasteAs", "invertSelection"],
        "settings.menus.clipboard_and_selection",
        "clipboard",
    ),
    (&[ACTIONS], "settings.menus.custom_actions", "zap"),
];

/// Whether Settings > Menus can change this canonical row ID.
pub fn has_switch(id: &str) -> bool {
    SWITCHES.iter().any(|(ids, _, _)| ids.contains(&id))
}

fn state(hidden: &[String], ids: &[&str]) -> Master {
    let on = ids.iter().filter(|id| !is_hidden(hidden, id)).count();
    match on {
        0 => Master::None,
        on if on == ids.len() => Master::All,
        _ => Master::Some,
    }
}

pub fn toggle(hidden: &[String], ids: &[&str]) -> Vec<String> {
    let mut next: Vec<_> = hidden
        .iter()
        .filter(|id| !ids.contains(&canonical_hidden_id(id)))
        .cloned()
        .collect();
    if state(hidden, ids) == Master::All {
        next.extend(ids.iter().map(|id| (*id).to_owned()));
    }
    next
}

pub fn rows(hidden: &[String], key_hints: bool) -> Vec<Row> {
    let mut out: Vec<_> = SWITCHES
        .iter()
        .map(|&(ids, label, glyph)| {
            let mut row = Row::check(ids[0], label, glyph, state(hidden, ids) == Master::All);
            row.ids = ids.to_vec();
            if ids == ["delete"] {
                row.role = Role::Error;
                row.value = Text::Key("settings.menus.off_by_default");
            } else if state(hidden, ids) == Master::Some {
                row.value = Text::Key("settings.choice.custom");
            }
            row
        })
        .collect();
    out.extend([
        Row::group("settings.menus.group_shortcuts"),
        Row::check(
            "keyHints",
            "settings.menus.key_hints",
            "keyboard",
            key_hints,
        ),
        Row::hint(Text::Key("settings.menus.key_hints_hint")),
        Row::group("settings.menus.group_always_shown"),
        Row {
            id: "open".into(),
            glyph: "folder-open",
            ..Row::new(Kind::Lock, Text::Key("settings.menus.open"))
        },
    ]);
    out
}

#[cfg(test)]
#[path = "menus_tests.rs"]
mod tests;
