//! The About default switch follows the queried desktop handler and keeps working until both follow-up jobs finish.
use flea::udiskierule::{Config, Facts};
use flea::ui_logic_settings_pages::{
    rows::{Kind, Role, Row},
    Text,
};

pub const DESKTOP: &str = "com.thisisgm.flea.desktop";
const READ_PACKAGED: u8 = 1;
const READ_HANDLERS: u8 = 2;

#[derive(Clone, Default)]
pub struct Claim {
    pub handler: String,
    /// The queried `x-scheme-handler/trash` desktop id, read beside `handler`.
    pub trash_handler: String,
    /// True when Omarchy's dock still pins a default file manager (`folio` or `org.gnome.Nautilus`).
    pub dock_default_unclaimed: bool,
    /// What the handler's desktop entry calls itself, read beside it off the UI thread.
    pub name: String,
    pub packaged: bool,
    pub running: bool,
    pub claiming: bool,
    pub note: Option<(Text, Role)>,
    pub revision: u64,
    pub read_generation: u64,
    pub read_pending: u8,
    pub probed: bool,
    pub udiskie: Udiskie,
}

/// The separate encrypted-drive switch: `flea --udiskie [off]` and the facts read off the UI thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Udiskie {
    /// None until the first read lands.
    pub facts: Option<Facts>,
    pub running: bool,
    pub claiming: bool,
    pub note: Option<(Text, Role)>,
    pub revision: u64,
}

impl Udiskie {
    pub fn on(&self) -> bool {
        self.facts.is_some_and(|facts| facts.config == Config::Flea)
    }

    pub fn inert(&self) -> bool {
        // A udiskie on another config reads nothing Flea writes, but a rule already written can still be taken back.
        self.running
            || self.facts.is_none_or(|facts| {
                !facts.installed
                    || facts.config == Config::User
                    || (facts.custom_config && !self.on())
            })
    }

    pub fn start(&mut self) -> Option<bool> {
        if self.inert() {
            return None;
        }
        self.revision += 1;
        self.running = true;
        self.claiming = !self.on();
        self.note = Some((Text::Key("settings.default.udiskie_working"), Role::None));
        Some(self.claiming)
    }

    /// Takes a finished run at a new revision, so a read begun before it landed is dropped.
    pub fn land(&mut self, mut next: Udiskie) {
        next.revision = self.revision.wrapping_add(1);
        *self = next;
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut out = vec![Row {
            id: "unlockEncryptedDrives".into(),
            glyph: "drive-unlock",
            on: self.on(),
            inert: self.inert(),
            ..Row::new(Kind::Check, Text::Key("settings.default.udiskie_label"))
        }];
        let (label, role) = self.note.clone().unwrap_or_else(|| {
            let (key, role) = match self.facts {
                Some(facts) if !facts.installed => {
                    ("settings.default.udiskie_absent", Role::Foreground)
                }
                Some(facts) if facts.config == Config::User || facts.custom_config => {
                    ("settings.default.udiskie_owned", Role::Foreground)
                }
                _ if self.on() => ("settings.default.udiskie_on", Role::Foreground),
                _ => ("settings.default.udiskie_off", Role::None),
            };
            (Text::Key(key), role)
        });
        // This note wraps like any other hint: it explains the switch, and a failure ends on the command to run.
        out.push(Row {
            role,
            ..Row::hint(label)
        });
        out
    }
}

impl Claim {
    /// Starts a fresh About read without advancing the action revision, so an in-flight claim can still land.
    pub fn begin_read(&mut self) -> u64 {
        self.read_generation = self.read_generation.wrapping_add(1);
        self.read_pending = READ_PACKAGED | READ_HANDLERS;
        self.read_generation
    }
    pub fn read_pending(&self) -> bool {
        self.read_pending != 0
    }
    pub fn packaged_pending(&self) -> bool {
        self.read_pending & READ_PACKAGED != 0
    }
    pub fn inert(&self) -> bool {
        self.running || !self.packaged || self.read_pending()
    }
    pub fn apply_packaged(&mut self, generation: u64, revision: u64, packaged: bool) -> bool {
        if self.running || self.read_generation != generation || self.revision != revision {
            return false;
        }
        self.packaged = packaged;
        self.probed = true;
        self.read_pending &= !READ_PACKAGED;
        true
    }
    pub fn apply_handlers(
        &mut self,
        generation: u64,
        revision: u64,
        handler: String,
        trash_handler: String,
        dock_default_unclaimed: bool,
        name: String,
    ) -> bool {
        if self.running || self.read_generation != generation || self.revision != revision {
            return false;
        }
        self.handler = handler;
        self.trash_handler = trash_handler;
        self.dock_default_unclaimed = dock_default_unclaimed;
        self.name = name;
        self.read_pending &= !READ_HANDLERS;
        true
    }
    /// Takes a finished default run, keeping the drive switch as it stands now rather than as the run's copy held it.
    /// The new revision drops a handler read begun before the run landed.
    /// Returns true when an About reopen superseded the run's snapshot and a fresh read must now run.
    pub fn land(&mut self, done: Claim) -> bool {
        let udiskie = std::mem::take(&mut self.udiskie);
        let revision = self.revision.wrapping_add(1);
        let read_generation = self.read_generation;
        let superseded = read_generation != done.read_generation;
        let read_pending = if superseded {
            READ_PACKAGED | READ_HANDLERS
        } else {
            0
        };
        *self = Claim {
            udiskie,
            revision,
            read_generation,
            read_pending,
            ..done
        };
        superseded
    }
    /// The file manager as About shows it: by its own name, or by its id until one is read.
    pub fn shown(&self) -> String {
        if self.name.is_empty() {
            self.handler.clone()
        } else {
            self.name.clone()
        }
    }
    /// True only when Flea owns `inode/directory`, `x-scheme-handler/trash`, and no default dock pin remains.
    pub fn claimed(&self) -> bool {
        self.handler == DESKTOP && self.trash_handler == DESKTOP && !self.dock_default_unclaimed
    }
    pub fn start(&mut self) -> Option<bool> {
        if self.inert() {
            return None;
        }
        self.revision += 1;
        self.running = true;
        self.claiming = !self.claimed();
        self.note = Some((
            Text::Key(if self.claiming {
                "settings.default.claiming"
            } else {
                "settings.default.releasing"
            }),
            Role::None,
        ));
        Some(self.claiming)
    }
    pub fn rows(&self) -> Vec<Row> {
        let mut out = vec![Row {
            id: "makeDefault".into(),
            on: self.claimed(),
            inert: self.inert(),
            ..Row::new(Kind::Check, Text::Key("settings.default.label"))
        }];
        let note = self.note.clone().or_else(|| {
            if self.probed && !self.packaged {
                Some((Text::Key("settings.default.uninstalled"), Role::Foreground))
            } else if self.claimed() {
                Some((Text::Key("settings.default.on"), Role::Foreground))
            } else {
                None
            }
        });
        if let Some((label, role)) = note {
            out.push(Row {
                role,
                ..Row::hint(label)
            });
        }
        out.extend(self.udiskie.rows());
        out
    }
}

#[cfg(test)]
#[path = "claim_fit_tests.rs"]
mod fit_tests;
#[cfg(test)]
#[path = "claim_nav_tests.rs"]
mod nav_tests;
#[cfg(test)]
#[path = "search_claim_nav_tests.rs"]
mod search_nav_tests;
#[cfg(test)]
#[path = "claim_tests.rs"]
mod tests;
