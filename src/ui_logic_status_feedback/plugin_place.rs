//! Fixed plugin place refusals emitted by the GUI router and virtual place model.

const REASONS: [(&str, &str); 12] = [
    ("plugin is unavailable", "plugins.place.unavailable"),
    (
        "plugin is unavailable. enable it in settings, plugins",
        "plugins.place.unavailable_enable",
    ),
    (
        "destination already exists",
        "plugins.place.destination_exists",
    ),
    (
        "this operation is unavailable in a plugin place",
        "plugins.place.operation_unavailable",
    ),
    (
        "plugin selection changed. reopen the menu",
        "plugins.place.selection_changed",
    ),
    (
        "delete confirmation expired. review the selection again",
        "plugins.place.delete_expired",
    ),
    (
        "this menu operation is unavailable in a plugin place",
        "plugins.place.menu_unavailable",
    ),
    (
        "copy between different plugin places is unavailable",
        "plugins.place.cross_plugin_copy",
    ),
    ("plugin request queue is full", "plugins.place.busy"),
    ("the plugin is busy. try again", "plugins.place.busy"),
    ("plugin place owner has stopped", "plugins.place.stopped"),
    (
        "the plugin stopped. reopen this place",
        "plugins.place.stopped",
    ),
];

/// The catalog key for a fixed plugin place refusal sentence, compared whole and case folded.
pub fn reason(message: &str) -> Option<&'static str> {
    let text = message.trim().trim_end_matches('.').to_lowercase();
    REASONS
        .iter()
        .find(|(words, _)| *words == text)
        .map(|(_, key)| *key)
}

#[cfg(test)]
#[path = "plugin_place_tests.rs"]
mod tests;
