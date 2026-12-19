//! The user's own key file: chords bound to built-in, plugin, or folder actions, in keys.toml's table shape.
use super::actions::Id;
use super::{Input, PRESET_KEYS, SHARED_KEYS};

/// Where the file lives under the config home (`$XDG_CONFIG_HOME`, else `~/.config`).
pub const FILE: &str = "flea/keys.toml";
pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_BINDINGS: usize = 256;
/// The action a Remove entry names: with `replaces`, the chord stops running that action; without it, v0.4.3's unknown action.
pub const NONE: &str = "none";
const GOTO: &str = "goto";
// Chords the window reads before the key table, so a binding there could never fire.
const RESERVED: [(u8, &str); 2] = [(super::CONTROL, "Q"), (super::CONTROL, "P")];
const PUNCTUATION: &[(&str, &str)] = &[
    ("/", "Slash"),
    ("\\", "Backslash"),
    (";", "Semicolon"),
    ("'", "Apostrophe"),
    ("\u{60}", "QuoteLeft"),
    (",", "Comma"),
    (".", "Period"),
    ("=", "Equal"),
    ("+", "Plus"),
    ("-", "Minus"),
    ("_", "Underscore"),
    (">", "Greater"),
    ("<", "Less"),
    ("[", "BracketLeft"),
    ("]", "BracketRight"),
    ("?", "Question"),
    (":", "Colon"),
    ("\"", "QuoteDbl"),
    ("~", "AsciiTilde"),
    ("|", "Bar"),
    ("{", "BraceLeft"),
    ("}", "BraceRight"),
    ("!", "Exclam"),
    ("@", "At"),
    ("#", "NumberSign"),
    ("$", "Dollar"),
    ("%", "Percent"),
    ("^", "AsciiCircum"),
    ("&", "Ampersand"),
    ("*", "Asterisk"),
    ("(", "ParenLeft"),
    (")", "ParenRight"),
];

pub fn punctuation(key: &str) -> Option<&'static str> {
    PUNCTUATION
        .iter()
        .find(|(symbol, _)| *symbol == key)
        .map(|(_, name)| *name)
}

const MODS: [(&str, u8); 9] = [
    ("none", 0),
    ("text", 0),
    ("ctrl", super::CONTROL),
    ("shift", super::SHIFT),
    ("ctrlshift", super::CONTROL | super::SHIFT),
    ("alt", super::ALT),
    ("super", super::SUPER),
    ("supershift", super::SUPER | super::SHIFT),
    ("superalt", super::SUPER | super::ALT),
];
const SHARED: [(&str, &str); 9] = [
    ("alt", "alt"),
    ("super", "super"),
    ("supershift", "supershift"),
    ("superalt", "superalt"),
    ("ctrlshift", "ctrlshift"),
    ("ctrl", "ctrl"),
    ("shift", "shift"),
    ("code", "none"),
    ("text", "text"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserBinding {
    /// A preset name, or "all".
    pub preset: String,
    pub mods: &'static str,
    pub mask: u8,
    pub key: String,
    pub action: String,
    /// The configured folder for a goto binding, before home expansion.
    pub path: Option<String>,
    /// The built-in action this chord is taken from where a preset binds it there; absent in every v0.4.3 file.
    pub replaces: Option<String>,
    /// The 1-based line of the block's header, for messages.
    pub line: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub line: usize,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserKeys {
    pub bindings: Vec<UserBinding>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The binding is not for this preset, or names a plugin action no enabled plugin declares.
    Inactive,
    Live,
    /// The built-in action that already answers this chord in the preset, or "" for a chord the window reserves.
    Taken(&'static str),
    /// An earlier live binding holds the same chord.
    Repeated,
    /// No built-in action has this id.
    Unknown,
    /// The active layout cannot supply the raw state needed to verify this binding.
    Unavailable,
    /// Live, and the chord is taken from this built-in action, which the preset binds it to (`replaces`).
    Replaces(&'static str),
    /// `action = "none"`: the chord no longer runs this built-in action (`replaces`).
    Removed(&'static str),
}

impl Verdict {
    /// The binding answers its chord in this preset, before or instead of the key table.
    pub fn answers(&self) -> bool {
        matches!(self, Self::Live | Self::Replaces(_))
    }
}

impl UserBinding {
    pub fn is_plugin(&self) -> bool {
        is_plugin_id(&self.action)
    }

    /// A Remove entry: `action = "none"` with the built-in action it takes the chord from.
    pub fn removes(&self) -> bool {
        self.action == NONE && self.replaced().is_some()
    }

    /// The key table's id for `replaces`, which the parser accepts only as a built-in action.
    pub fn replaced(&self) -> Option<&'static str> {
        self.replaces.as_deref().and_then(builtin)
    }

    pub fn input(&self) -> Input<'_> {
        if self.mods == "text" {
            Input {
                key: "",
                text: &self.key,
                modifiers: 0,
            }
        } else {
            Input {
                key: &self.key,
                text: "",
                modifiers: self.mask,
            }
        }
    }

    /// The same rule a generated row matches with: text rows take their character with or without Shift.
    pub fn matches(&self, input: Input<'_>) -> bool {
        let mask = input.modifiers & super::MODIFIER_MASK;
        if self.mods == "text" {
            mask & !super::SHIFT == 0 && input.text == self.key
        } else {
            mask == self.mask && input.key.eq_ignore_ascii_case(&self.key)
        }
    }

    /// The chord spelled the way keys.toml's `keys` column spells it: ctrl-shift-k, f5, K.
    pub fn keys(&self) -> String {
        self.chord_label(false)
    }

    pub fn sheet_keys(&self) -> String {
        self.chord_label(true)
    }

    fn chord_label(&self, symbols: bool) -> String {
        if self.mods == "text" {
            return self.key.clone();
        }
        let prefix = match self.mods {
            "ctrl" => "ctrl-",
            "shift" => "shift-",
            "ctrlshift" => "ctrl-shift-",
            "alt" => "alt-",
            "super" => "super-",
            "supershift" => "super-shift-",
            "superalt" => "super-alt-",
            _ => "",
        };
        let key = if self.key.eq_ignore_ascii_case("return") {
            "enter".to_owned()
        } else if symbols
            && let Some((symbol, _)) = PUNCTUATION.iter().find(|(_, name)| *name == self.key)
        {
            (*symbol).into()
        } else {
            self.key.to_ascii_lowercase()
        };
        format!("{prefix}{key}")
    }

    /// The shortcut sheet's row for this entry: its action, and for a folder jump its folder too, so two jumps stay two rows.
    pub fn row_id(&self) -> std::borrow::Cow<'_, str> {
        match &self.path {
            Some(path) => goto_row(path).into(),
            None => self.action.as_str().into(),
        }
    }

    /// Whether this entry belongs to the sheet row `id`: it is that row's own, or it takes a key from that built-in action.
    pub fn names(&self, id: &str) -> bool {
        self.row_id() == id || self.replaces.as_deref() == Some(id)
    }

    pub(crate) fn applies(&self, preset: &str) -> bool {
        self.preset == "all" || self.preset == preset
    }

    pub fn required_modifiers(&self) -> [u8; 2] {
        if self.mods == "text" {
            [0, super::SHIFT]
        } else {
            [self.mask; 2]
        }
    }
}

/// A folder jump's row id. No action id holds a space, so it never names another row.
pub fn goto_row(path: &str) -> String {
    format!("{GOTO} {path}")
}

/// The folder a row id from `goto_row` jumps to.
pub fn goto_path(row: &str) -> Option<&str> {
    row.strip_prefix(GOTO)?.strip_prefix(' ')
}

/// `plugin:action`, the leaf form a plugin menu row dispatches, as `flea --action` reads it.
pub fn is_plugin_id(id: &str) -> bool {
    matches!(super::actions::parse(id), Some(Id::Plugin { .. }))
}

/// The key table's own `&'static str` for a built-in action id, through the one resolver `flea --action` uses.
pub fn builtin(id: &str) -> Option<&'static str> {
    match super::actions::parse(id) {
        Some(Id::Builtin(action)) => Some(action),
        _ => None,
    }
}

/// The label catalog key the key table gives a built-in action.
pub fn builtin_label(id: &str) -> Option<&'static str> {
    PRESET_KEYS
        .iter()
        .chain(SHARED_KEYS)
        .find(|row| row.action == id && !row.label_key.is_empty())
        .map(|row| row.label_key)
}

impl UserKeys {
    pub fn has_plugin_bindings(&self) -> bool {
        self.bindings.iter().any(UserBinding::is_plugin)
    }
}

#[path = "user_projection.rs"]
mod projection;
pub use projection::{Projection, Sample};

#[path = "user_parse.rs"]
mod parse;
pub use parse::parse;

#[path = "user_chord.rs"]
mod chord;
pub use chord::{Chord, Held, Refusal, Stroke};

#[path = "user_write.rs"]
pub mod write;

#[cfg(test)]
#[path = "user_test_projection.rs"]
mod test_projection;

#[cfg(test)]
#[path = "user_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "user_corpus_tests.rs"]
mod corpus_tests;

#[cfg(test)]
#[path = "user_replace_tests.rs"]
mod replace_tests;

#[cfg(test)]
#[path = "user_chord_tests.rs"]
mod chord_tests;

#[cfg(test)]
#[path = "user_repair_tests.rs"]
mod repair_tests;
