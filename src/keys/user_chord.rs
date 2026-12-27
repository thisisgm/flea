//! What a recorded chord meets in a preset, and the keys.toml change each key edit makes from it.
use super::write::{Change, NewEntry};
use super::{
    builtin,
    parse::{known_key, text_key},
    UserBinding, UserKeys, Verdict, MODS, NONE, RESERVED,
};
use crate::keys::{
    lookup_either, Binding, Context, Frontend, Input, Match, MODIFIER_MASK, PRESET_KEYS, SHARED_KEYS,
    SHIFT,
};

/// One chord in keys.toml's own words: a `mods` name and the key as the key table spells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub mods: &'static str,
    pub key: String,
}

impl Stroke {
    /// A pressed key and its held modifiers as a keys.toml table can hold them, or None where no table can.
    pub fn new(key: &str, modifiers: u8) -> Option<Self> {
        let mask = modifiers & MODIFIER_MASK;
        let (mods, _) = MODS
            .iter()
            .find(|(name, held)| *name != "text" && *held == mask)?;
        Some(Self {
            mods,
            key: spelled(key)?,
        })
    }

    /// The character a press typed, as a `text` entry holds it: one case of a letter, where its key alone would take
    /// both cases and so the action Caps Lock gives the other.
    pub fn typed(input: Input<'_>) -> Option<Self> {
        (input.modifiers & MODIFIER_MASK & !SHIFT == 0 && text_key(input.text)).then(|| Self {
            mods: "text",
            key: input.text.to_owned(),
        })
    }

    /// A key table row's own chord, which a Remove entry repeats so it matches the row exactly.
    pub fn of_row(row: &Binding) -> Option<Self> {
        let (mods, _) = MODS.iter().find(|(name, _)| *name == row.mods)?;
        Some(Self {
            mods,
            key: row.key.to_owned(),
        })
    }
}

// Sample input: "f5", "pageup", "k". The key table's spelling, so the parser reads it back as the same key.
fn spelled(key: &str) -> Option<String> {
    if let Some((_, name)) = crate::keys::punctuation::punctuation(key) {
        return Some(name.to_owned());
    }
    let mut chars = key.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
        (Some(_), None) | (None, _) => return None,
        _ => match key
            .strip_prefix(['f', 'F'])
            .and_then(|n| n.parse::<u8>().ok())
        {
            Some(n) => format!("F{n}"),
            None => PRESET_KEYS
                .iter()
                .chain(SHARED_KEYS)
                .find(|row| {
                    row.mods != "text" && row.key.len() > 1 && row.key.eq_ignore_ascii_case(key)
                })?
                .key
                .to_owned(),
        },
    };
    known_key(&key).then_some(key)
}

/// What a chord pressed for Add Key meets in the active preset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chord {
    /// Nothing answers it: Add Key writes a plain entry.
    Free,
    /// Free because the user entry at this index removed the preset's key; Add Key rewrites that entry.
    Removed(usize),
    /// The action being edited already answers it.
    Same,
    /// Flea keeps it: the window reads it first (ctrl-q, ctrl-p), a two-key sequence arms on it, or the table mutes it.
    Reserved,
    /// No keys.toml table holds this key or this set of modifiers.
    Unwritable,
    /// The preset binds it to this action off the sheet ([ and ]); only a hand edit changes it.
    OffSheet(&'static str),
    /// The preset binds it to this built-in action; with an index, Replace adds `replaces` to that refused own entry.
    Preset(&'static str, Option<usize>),
    /// The user entry at this index answers it; Replace removes that entry.
    User(usize),
}

/// Why a key edit was not written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The chord is not one Add Key may write (Same, Reserved, Unwritable or OffSheet).
    Chord(Chord),
    /// keys.toml changed since it was read; nothing was written.
    Changed,
    /// keys.toml is not a file Flea can read back whole (too large, not UTF-8, not TOML).
    Unreadable,
    /// The change would pass MAX_BINDINGS or MAX_BYTES.
    Full,
    /// The write itself failed, or the result would not read back as planned.
    Failed(String),
}

/// One key an action holds, as the sheet lists it for Remove.
#[derive(Clone, Copy, Debug)]
pub enum Held<'a> {
    /// The user entry at this index.
    User(usize),
    /// A key table row the active preset gives the action.
    Preset(&'a Binding),
}

impl UserKeys {
    /// What `inputs` (one press, in `event_inputs` order) meets when Add Key records it for `action` in `preset`.
    pub fn chord(
        &self,
        preset: &str,
        inputs: [Option<Input<'_>>; 2],
        action: &str,
        verdicts: &[Verdict],
    ) -> (Chord, Option<Stroke>) {
        self.chord_read(preset, inputs, inputs, action, verdicts)
    }

    /// `chord` for a window that reads the press another way, as a mirrored one reads Left and Right: user entries
    /// match `inputs`, the keys pressed, and the key table answers for `read`, as dispatch asks it.
    pub fn chord_read(
        &self,
        preset: &str,
        inputs: [Option<Input<'_>>; 2],
        read: [Option<Input<'_>>; 2],
        action: &str,
        verdicts: &[Verdict],
    ) -> (Chord, Option<Stroke>) {
        let stroke = inputs
            .iter()
            .flatten()
            .find_map(|input| Stroke::new(input.key, input.modifiers));
        let Some(stroke) = stroke else {
            return (Chord::Unwritable, None);
        };
        let mask = MODS
            .iter()
            .find(|(name, _)| *name == stroke.mods)
            .map_or(0, |(_, mask)| *mask);
        if RESERVED
            .iter()
            .any(|(held, key)| *held == mask && stroke.key.eq_ignore_ascii_case(key))
        {
            return (Chord::Reserved, Some(stroke));
        }
        let preset = crate::keys::preset(preset);
        let pressed = |index: &usize| {
            let binding = &self.bindings[*index];
            binding.applies(preset) && inputs.iter().flatten().any(|input| binding.matches(*input))
        };
        let table = match read {
            [Some(first), second] => {
                let found = lookup_either(preset, Context::Listing, Frontend::Gui, first, second);
                if read == inputs {
                    found
                } else {
                    crate::keys::mirrored_pane(found)
                }
            }
            _ => Match::Unbound,
        };
        let standing = verdicts.iter().enumerate().take(self.bindings.len());
        let mut own = None;
        for (index, verdict) in standing.filter(|(index, _)| pressed(index)) {
            match verdict {
                Verdict::Replaces(from)
                    if table != Match::Unbound && table != Match::Action(from) => {}
                _ if verdict.answers() && self.bindings[index].action == action => {
                    return (Chord::Same, Some(stroke))
                }
                _ if verdict.answers() => return (Chord::User(index), Some(stroke)),
                Verdict::Removed(from) if table == Match::Action(from) => {
                    return (Chord::Removed(index), Some(stroke))
                }
                Verdict::Taken(_)
                    if self.bindings[index].action == action
                        && self.bindings[index].replaces.is_none() =>
                {
                    own.get_or_insert(index);
                }
                _ => {}
            }
        }
        let chord = match table {
            Match::Action(found) if builtin(action) == Some(found) => Chord::Same,
            Match::Action(found) if off_sheet(preset, found, read) => Chord::OffSheet(found),
            // The first key of a two-key sequence (vim's d of dd): the window arms on it before any user key.
            Match::Action(found) if builtin(found).is_none() => Chord::Reserved,
            Match::Action(found) => Chord::Preset(found, own),
            Match::Suppressed => Chord::Reserved,
            Match::Unbound => Chord::Free,
        };
        (chord, Some(stroke))
    }

    /// The change Add Key makes once the person accepts `chord` for `action` (Replace included).
    pub fn add_key(&self, stroke: &Stroke, action: &str, chord: &Chord) -> Result<Change, Refusal> {
        let entry = |replaces: Option<&str>| NewEntry {
            stroke: stroke.clone(),
            action: action.to_owned(),
            replaces: replaces.map(str::to_owned),
        };
        let (drop, replaces) = match chord {
            Chord::Free => (None, None),
            Chord::Preset(from, Some(index)) => {
                self.bindings.get(*index).ok_or(Refusal::Changed)?;
                return Ok(Change {
                    replace: vec![(*index, (*from).to_owned())],
                    ..Change::default()
                });
            }
            Chord::Preset(from, None) => (None, Some(*from)),
            // The entry that held the chord goes; whatever preset action it took the chord from is still taken.
            Chord::Removed(index) | Chord::User(index) => {
                let other = self.bindings.get(*index).ok_or(Refusal::Changed)?;
                (Some(*index), other.replaced())
            }
            refused => return Err(Refusal::Chord(refused.clone())),
        };
        // Taking a chord back for the very action a preset gives it is the preset's own key again.
        let add = (replaces.is_none() || replaces != builtin(action)).then(|| entry(replaces));
        Ok(Change {
            drop: drop.into_iter().collect(),
            add: add.into_iter().collect(),
            ..Change::default()
        })
    }

    /// The change Remove makes: the user's own entry goes, or a preset key gets an `action = "none"` entry.
    pub fn remove_key(&self, held: Held<'_>) -> Result<Change, Refusal> {
        match held {
            // One key in Your Keys may be several entries for the same chord and action (one per preset it took).
            Held::User(index) if index < self.bindings.len() => {
                let own = &self.bindings[index];
                let twin = |other: &UserBinding| {
                    other.action == own.action
                        && other.mods == own.mods
                        && other.key.eq_ignore_ascii_case(&own.key)
                };
                Ok(Change {
                    drop: (0..self.bindings.len())
                        .filter(|other| twin(&self.bindings[*other]))
                        .collect(),
                    ..Change::default()
                })
            }
            Held::User(_) => Err(Refusal::Changed),
            Held::Preset(row) if !row.sheet => Err(Refusal::Chord(Chord::OffSheet(row.action))),
            Held::Preset(row) if builtin(row.action).is_none() => {
                Err(Refusal::Chord(Chord::Reserved))
            }
            Held::Preset(row) => {
                let stroke = Stroke::of_row(row).ok_or(Refusal::Chord(Chord::Unwritable))?;
                Ok(Change {
                    add: vec![NewEntry {
                        stroke,
                        action: NONE.to_owned(),
                        replaces: Some(row.action.to_owned()),
                    }],
                    ..Change::default()
                })
            }
        }
    }

    /// Whether any entry names the row `id` (`row_id`) or takes a key from it: what Reset to Default would remove.
    pub fn touches(&self, id: &str) -> bool {
        self.bindings.iter().any(|binding| binding.names(id))
    }

    /// File entries Reset removes for this row. An entry without a resolved owner can still be repaired by its name.
    pub fn row_entries<'a>(
        &'a self,
        id: &'a str,
        verdicts: Option<&'a [Verdict]>,
    ) -> impl Iterator<Item = usize> + 'a {
        self.bindings
            .iter()
            .enumerate()
            .filter_map(move |(index, entry)| {
                let verdict = verdicts.and_then(|verdicts| verdicts.get(index));
                entry.names_resolved(id, verdict).then_some(index)
            })
    }

    /// Reset to Default for one row: every entry naming it, in every preset. A folder jump's row names its folder, so
    /// the jumps to other folders stay.
    pub fn reset_action(&self, id: &str) -> Change {
        Change {
            drop: self.row_entries(id, None).collect(),
            ..Change::default()
        }
    }

    /// Whether a change planned here holds on the live layout. `before` and `after` are this file's verdicts and the
    /// verdicts of the file as it would read back: every entry the change adds or amends must answer its chord, and no
    /// entry that stood before may stop standing.
    pub fn holds(&self, change: &Change, before: &[Verdict], after: &[Verdict]) -> bool {
        let stands =
            |verdict: &Verdict| verdict.answers() || matches!(verdict, Verdict::Removed(_));
        let kept: Vec<usize> = (0..self.bindings.len())
            .filter(|index| !change.drop.contains(index))
            .collect();
        if before.len() != self.bindings.len() || after.len() != kept.len() + change.add.len() {
            return false;
        }
        let amended = |index: &usize| change.replace.iter().any(|(at, _)| at == index);
        kept.iter()
            .zip(after)
            .all(|(was, now)| stands(now) || !(stands(&before[*was]) || amended(was)))
            && after[kept.len()..].iter().all(stands)
    }

    /// Reset All: every entry that is a binding; comments and unreadable lines stay.
    pub fn reset_all(&self) -> Change {
        Change {
            drop: (0..self.bindings.len()).collect(),
            ..Change::default()
        }
    }
}

// The preset's row for this press names `action` and stays off the sheet.
fn off_sheet(preset: &str, action: &str, inputs: [Option<Input<'_>>; 2]) -> bool {
    PRESET_KEYS.iter().chain(SHARED_KEYS).any(|row| {
        !row.sheet
            && row.action == action
            && (row.preset == "all" || row.preset == preset)
            && row.applies(Context::Listing, Frontend::Gui)
            && inputs.iter().flatten().any(|input| row.matches(*input))
    })
}
