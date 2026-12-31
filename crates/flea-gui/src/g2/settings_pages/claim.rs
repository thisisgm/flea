//! The About default switch follows the queried desktop handler and keeps working until both follow-up jobs finish.
use flea::udiskierule::{Config, Facts};
use flea::ui_logic_settings_pages::{
    rows::{Kind, Role, Row},
    Text,
};

pub const DESKTOP: &str = "com.thisisgm.flea.desktop";
#[derive(Clone, Default)]
pub struct Claim {
    pub handler: String,
    /// The queried `x-scheme-handler/trash` desktop id, read beside `handler`.
    pub trash_handler: String,
    /// What the handler's desktop entry calls itself, read beside it off the UI thread.
    pub name: String,
    pub packaged: bool,
    pub running: bool,
    pub claiming: bool,
    pub note: Option<(Text, Role)>,
    pub revision: u64,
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
    /// Takes a finished default run, keeping the drive switch as it stands now rather than as the run's copy held it.
    /// The new revision drops a handler read begun before the run landed.
    pub fn land(&mut self, done: Claim) {
        let udiskie = std::mem::take(&mut self.udiskie);
        let revision = self.revision.wrapping_add(1);
        *self = Claim {
            udiskie,
            revision,
            ..done
        };
    }
    /// The file manager as About shows it: by its own name, or by its id until one is read.
    pub fn shown(&self) -> String {
        if self.name.is_empty() {
            self.handler.clone()
        } else {
            self.name.clone()
        }
    }
    /// True only when Flea owns both `inode/directory` and `x-scheme-handler/trash`.
    pub fn claimed(&self) -> bool {
        self.handler == DESKTOP && self.trash_handler == DESKTOP
    }
    pub fn start(&mut self) -> Option<bool> {
        if self.running || !self.packaged {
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
            inert: self.running || !self.packaged,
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
