//! The LocalSend card's pure state: discovery, device choice, transfer and dismissal.
//!
//! The window owns processes and widgets. This module only turns the backend's discovery and
//! verdict snapshots into the one card's phase and the effects its host must run.
#[path = "dialogue_transfer.rs"]
mod transfer;

use crate::i18n::I18n;

/// A discovery turn is a CLI run, not a listener. Leave a breath between runs so a send can bind.
pub const SCAN_EVERY: u64 = 2600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Looking,
    Empty,
    Refused,
    Ready,
    Sending,
    Failed,
}

impl Phase {
    pub fn urgent(self) -> bool {
        self == Self::Failed
    }

    pub fn pickable(self) -> bool {
        self == Self::Ready
    }

    pub fn sending(self) -> bool {
        self == Self::Sending
    }

    pub fn retryable(self) -> bool {
        matches!(self, Self::Empty | Self::Refused | Self::Failed)
    }

    fn key(self) -> Option<&'static str> {
        match self {
            // These existing catalog entries carry the same words; the card adds no catalog keys.
            Self::Looking => Some("menu.airdrop.looking"),
            Self::Empty => Some("settings.words.localsend_no_peers"),
            Self::Refused | Self::Ready | Self::Sending | Self::Failed => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Scan,
    /// The peer id is the menu's stable `ip:`/`name:` identity, not a possibly duplicated name.
    Send {
        peer: String,
    },
    Cancel {
        job: u64,
    },
    /// The job id has not arrived yet; the host keeps this request until `roots` names it.
    CancelRequest {
        request: u64,
    },
    Closed,
}

/// One discovered device, retaining the identity a send needs beside its display label.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub address: String,
}

impl Device {
    pub fn label(&self) -> String {
        if self.address.is_empty() {
            self.name.clone()
        } else {
            format!("{} ({})", self.name, self.address)
        }
    }
}

/// The one card over the panes. A card belongs to one pane backend for its whole lifetime.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dialogue {
    pub opened: bool,
    pub side: usize,
    pub paths: Vec<String>,
    pub devices: Vec<Device>,
    pub phase: Phase,
    pub note: String,
    pub cursor: usize,
    /// The selected device's display name and id, kept while the transfer is out.
    pub peer: String,
    pub peer_id: String,
    pub request: u64,
    pub job: Option<u64>,
}

impl Dialogue {
    pub fn open(&mut self, side: usize, paths: Vec<String>) -> Vec<Effect> {
        *self = Self {
            opened: true,
            side,
            paths,
            ..Self::default()
        };
        vec![Effect::Scan]
    }

    /// Take the sender's latest discovery snapshot. A transfer owns the card until its verdict.
    pub fn answer(
        &mut self,
        checking: bool,
        answered: bool,
        refused: Option<String>,
        devices: Vec<Device>,
    ) -> bool {
        if !self.opened || matches!(self.phase, Phase::Sending | Phase::Failed) {
            return false;
        }
        // A background refresh keeps the last ready list pickable and visually stable. The next
        // answered snapshot replaces it; only an initial/empty look enters Phase::Looking.
        if checking && self.phase == Phase::Ready && !self.devices.is_empty() {
            return false;
        }
        let before = (
            self.phase,
            self.devices.clone(),
            self.cursor,
            self.note.clone(),
        );
        let selected = self
            .devices
            .get(self.cursor)
            .map(|device| device.id.clone());
        self.note = refused.unwrap_or_default();
        self.phase = if checking {
            // Cached peers may be present, but they are not a fresh pick until this look answers.
            Phase::Looking
        } else if !devices.is_empty() {
            Phase::Ready
        } else if self.note.is_empty() && !answered {
            Phase::Looking
        } else if self.note.is_empty() {
            Phase::Empty
        } else {
            Phase::Refused
        };
        self.devices = devices;
        self.cursor = if self.devices.is_empty() {
            0
        } else if let Some(id) = selected
            && let Some(at) = self.devices.iter().position(|device| device.id == id)
        {
            at
        } else {
            self.cursor.min(self.devices.len().saturating_sub(1))
        };
        (
            self.phase,
            self.devices.clone(),
            self.cursor,
            self.note.clone(),
        ) != before
    }

    pub fn move_cursor(&mut self, step: i32) -> bool {
        if !self.phase.pickable() || self.devices.len() < 2 {
            return false;
        }
        let last = self.devices.len() - 1;
        let next = self.cursor as i64 + i64::from(step);
        self.cursor = next.clamp(0, last as i64) as usize;
        true
    }

    /// Enter sends to the cursor, or asks again from an empty/refused card.
    pub fn confirm(&mut self) -> Vec<Effect> {
        if self.phase.pickable() {
            let Some(device) = self.devices.get(self.cursor).cloned() else {
                return Vec::new();
            };
            self.peer = device.name;
            self.peer_id = device.id.clone();
            self.phase = Phase::Sending;
            self.note.clear();
            return vec![Effect::Send { peer: device.id }];
        }
        if matches!(self.phase, Phase::Empty | Phase::Refused | Phase::Failed) {
            self.phase = Phase::Looking;
            self.note.clear();
            return vec![Effect::Scan];
        }
        Vec::new()
    }

    pub fn scan_again(&mut self) -> Vec<Effect> {
        if self.phase.sending() || !self.opened {
            return Vec::new();
        }
        self.phase = Phase::Looking;
        self.note.clear();
        vec![Effect::Scan]
    }

    /// Escape and the mouse Close/Cancel button take the same route.
    pub fn leave(&mut self) -> Vec<Effect> {
        if !self.opened {
            return Vec::new();
        }
        self.opened = false;
        let mut effects = Vec::new();
        if self.phase.sending() && self.request != 0 {
            if let Some(job) = self.job {
                effects.push(Effect::Cancel { job });
            } else {
                // The backend has not named the job yet. Keep the request so a later roots line
                // can still cancel it after this card has closed.
                effects.push(Effect::CancelRequest {
                    request: self.request,
                });
            }
        }
        effects.push(Effect::Closed);
        effects
    }

    pub fn caption(&self, i18n: &I18n) -> String {
        if !self.note.is_empty() {
            return self.note.clone();
        }
        if let Some(key) = self.phase.key() {
            return i18n.tr(key);
        }
        if self.phase.sending() {
            return super::localsend::sending(i18n, &self.peer, &self.paths);
        }
        String::new()
    }
}

#[cfg(test)]
#[path = "dialogue_tests.rs"]
mod tests;
