//! Settings > View > Opening "Drag files": when a press on a file or folder row may start a drag (#534).
use crate::jsondoc::Json;

/// The setting's key in ui.json, whose rule in src/uischema.rs takes only WORDS.
pub const KEY: &str = "fileDragMode";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileDragMode {
    /// Every row press that travels lifts its rows.
    #[default]
    Normal,
    /// Only a press that travels with Ctrl, Shift or both held lifts its rows.
    Modifier,
    /// No press lifts a row.
    Disabled,
}

impl FileDragMode {
    /// The stored words, in the order Settings draws them.
    pub const WORDS: [&'static str; 3] = ["normal", "modifier", "disabled"];

    /// The stored mode; an absent or unknown word reads Normal.
    pub fn stored(data: &Json) -> Self {
        match data.get(KEY).and_then(Json::as_str) {
            Some("modifier") => Self::Modifier,
            Some("disabled") => Self::Disabled,
            _ => Self::Normal,
        }
    }

    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }

    /// Whether a row press that travels with these keys held starts a file drag.
    pub fn lifts(self, ctrl: bool, shift: bool) -> bool {
        match self {
            Self::Normal => true,
            Self::Modifier => ctrl || shift,
            Self::Disabled => false,
        }
    }
}

#[cfg(test)]
#[path = "mode_tests.rs"]
mod tests;
