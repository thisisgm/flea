//! One single-flight GIO opener shared by rail and path dispatch; effects cross the worker and pane seams.
use crate::g2::device_rail::{
    process::{Job, Outcome},
    secret::Secret,
};
use flea::ui_logic_device_rail::Note;
use flea::ui_logic_network_shares::{self as logic, smb};
use std::collections::HashMap;

use super::mount_lifetime::completion;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Mount,
    /// A plain SMB mount that GVfs may answer from the system keyring; nothing here can answer a prompt.
    Keyring,
    Auth,
    Info,
    Shares,
    RepairPath,
    RepairRoot,
    Bridge,
}
#[derive(Debug)]
pub enum Effect {
    Run {
        generation: u64,
        phase: Phase,
        job: Job,
    },
    Kill(u64),
    Peek {
        generation: u64,
        path: String,
        count: usize,
    },
    EnsureBridge {
        generation: u64,
        path: String,
        label: String,
        origin: u64,
    },
    Open {
        path: String,
        uri: String,
        label: String,
        origin: u64,
    },
    OpenFile {
        path: String,
        uri: String,
        label: String,
        origin: u64,
    },
    RefreshMounts,
    Shares {
        uri: String,
        label: String,
        names: Vec<String>,
        origin: u64,
    },
    Completed {
        id: u64,
        uri: String,
        error: Option<&'static str>,
        args: Vec<String>,
        connect_failed: bool,
    },
    Retry {
        uri: String,
        label: String,
        origin: u64,
        error: &'static str,
        args: Vec<String>,
        connect_failed: bool,
        password: Secret,
    },
    Say {
        note: Note,
        origin: u64,
    },
    /// The bridge's Starting line, which stands with the busy mark until Settled.
    Starting {
        note: Note,
        origin: u64,
    },
    Settled {
        origin: u64,
    },
    /// Saves the password a server just took; the open goes on without it.
    Store {
        job: Job,
        origin: u64,
    },
    NotRemembered {
        origin: u64,
    },
}

#[derive(Debug)]
pub struct Request {
    pub id: u64,
    pub uri: String,
    pub label: String,
    pub origin: u64,
    pub mounted: bool,
    pub authenticated: bool,
    pub password: Secret,
    /// The card's Remember password box.
    pub remember: bool,
}
#[derive(Debug)]
pub(super) struct Flight {
    pub(super) request: Request,
    pub(super) phase: Phase,
    pub(super) due: u64,
    pub(super) failed: bool,
    /// Why the card asks again if gio info finds nothing mounted after a failed SMB attempt.
    pub(super) unproven: Option<&'static str>,
    pub(super) path: String,
    pub(super) root: String,
    pub(super) bridged: bool,
    /// How ssh names an online Tailnet machine it has never met, empty for every other open.
    pub(super) identities: Vec<String>,
}
#[derive(Debug)]
pub(super) struct BridgeWait {
    pub(super) generation: u64,
    pub(super) path: String,
    pub(super) request: Request,
}
#[derive(Debug, Default)]
pub struct Mounts {
    pub generation: u64,
    pub auth_binary: std::ffi::OsString,
    pub(super) flight: Option<Flight>,
    pub(super) bridges: Vec<BridgeWait>,
    pub(super) browsers: HashMap<u64, super::child::BrowserSession>,
    pub(super) passwords: HashMap<String, Secret>,
}

impl Mounts {
    pub fn stop_all(&mut self) {
        self.flight = None;
        self.bridges.clear();
        self.browsers.clear();
        self.passwords.clear();
        self.generation += 1;
    }
    pub fn busy(&self) -> bool {
        self.flight.is_some()
    }
    pub fn open_share(&mut self, request: Request, now: u64) -> Vec<Effect> {
        self.open_verified(request, Vec::new(), now)
    }
    /// An open whose host Tailscale has already authenticated; only a live Tailnet row may name identities, never a typed address.
    pub fn open_verified(
        &mut self,
        mut request: Request,
        identities: Vec<String>,
        now: u64,
    ) -> Vec<Effect> {
        if let Some(effects) = super::validate::refused(&request) {
            return effects;
        }
        if !super::validate::phone(&request.uri) {
            let address = logic::form::Form::saved_address(&request.uri)
                .ok()
                .or_else(|| super::routing::incomplete(&request.uri))
                .expect("validated address");
            request.uri = address.uri;
            if address.scheme == "nfs" {
                request.password.clear();
                request.authenticated = false;
            }
        }
        if self.busy() {
            return if request.id == 0 {
                vec![Effect::Say {
                    note: Note::new("network.another_opening", &[]),
                    origin: request.origin,
                }]
            } else {
                vec![Effect::Completed {
                    id: request.id,
                    uri: request.uri,
                    error: Some("network.another_opening"),
                    args: Vec::new(),
                    connect_failed: false,
                }]
            };
        }
        request.uri = logic::mounts::normalize(&request.uri);
        self.recall(&mut request);
        request.remember &= !request.password.is_empty();
        self.browsers.remove(&request.origin);
        self.generation += 1;
        let phase = if request.mounted {
            Phase::Info
        } else if super::keyring::may_answer(&request) {
            Phase::Keyring
        } else if request.authenticated
            || (!logic::keyless(&request.uri)
                && (!request.password.is_empty() || logic::credentialed(&request.uri)))
        {
            Phase::Auth
        } else {
            Phase::Mount
        };
        self.flight = Some(Flight {
            request,
            phase,
            due: now + 15_000,
            failed: false,
            unproven: None,
            path: String::new(),
            root: String::new(),
            bridged: false,
            identities,
        });
        if phase == Phase::Auth
            && self
                .flight
                .as_ref()
                .is_some_and(|f| f.request.password.is_empty())
        {
            return self.fail("network.password_needed");
        }
        self.run(phase, now)
    }
    pub fn exited(
        &mut self,
        generation: u64,
        phase: Phase,
        out: &Outcome,
        now: u64,
    ) -> Vec<Effect> {
        if generation != self.generation || !self.flight.as_ref().is_some_and(|f| f.phase == phase)
        {
            return Vec::new();
        }
        match phase {
            Phase::Mount => {
                let f = self.flight.as_mut().unwrap();
                f.failed = out.code != 0;
                // Only the helper of a Tailnet mount says why it stopped; its refusal of a host key still asks gio info.
                match out.code {
                    _ if f.identities.is_empty() => self.run(Phase::Info, now),
                    77 => self.fail("network.password_needed"),
                    124 => self.fail("network.no_answer"),
                    -1 | 126 | 127 => self.fail("network.no_prompt"),
                    _ => self.run(Phase::Info, now),
                }
            }
            Phase::Keyring if out.code == 0 => self.run(Phase::Info, now),
            Phase::Keyring => self.verify("network.password_needed", out.code, now),
            Phase::Auth if out.code == 0 => {
                let store = self.store_password();
                let mut effects = self.run(Phase::Info, now);
                effects.extend(store);
                effects
            }
            Phase::Auth if matches!(out.code, 1 | 2) && self.opens_smb() => {
                self.verify("network.failed", out.code, now)
            }
            Phase::Auth => self.fail(match out.code {
                124 => "network.no_answer",
                -1 | 126 | 127 => "network.no_prompt",
                77 => "network.password_refused",
                _ => "network.failed",
            }),
            Phase::Info => {
                let f = self.flight.as_mut().unwrap();
                let path = logic::local_path(&out.stdout);
                if out.code == 0 && !path.is_empty() {
                    f.path = path.into();
                    f.due = now + 15_000;
                    if !smb::matches(&f.request.uri, path) {
                        f.phase = Phase::RepairPath;
                        return vec![Effect::Peek {
                            generation,
                            path: path.into(),
                            count: 1,
                        }];
                    }
                    let effect = Effect::EnsureBridge {
                        generation,
                        path: path.into(),
                        label: f.request.label.clone(),
                        origin: f.request.origin,
                    };
                    let mut f = self.flight.take().unwrap();
                    f.request.password.clear();
                    let mut effects = completion(&f.request, None);
                    self.bridges.push(BridgeWait {
                        generation,
                        path: path.into(),
                        request: f.request,
                    });
                    effects.push(effect);
                    return effects;
                }
                let uri = &f.request.uri;
                let refused = f.failed && logic::keyless(uri);
                // An sftp server that let no key in, with or without a login in the address, wants a password; it has no shares to list.
                if refused
                    && f.identities.is_empty()
                    && (logic::credentialed(uri) || logic::bare_root(uri))
                {
                    return self.fail("network.password_needed");
                }
                if !refused && logic::bare_root(uri) {
                    return self.run(Phase::Shares, now);
                }
                let key = match f.unproven {
                    Some(key) => key,
                    None if f.failed => "network.refused",
                    None => "network.no_folder",
                };
                self.fail(key)
            }
            Phase::Shares => {
                let names: Vec<_> = out
                    .stdout
                    .lines()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                // A server that mounts for a guest and lists nothing is asking who is asking, so sign-in is offered, not refused.
                if out.code == 0
                    && names.is_empty()
                    && self.flight.as_ref().is_some_and(|f| guest(&f.request))
                {
                    return self.invite();
                }
                if out.code != 0 || names.is_empty() {
                    let unproven = self.flight.as_ref().and_then(|f| f.unproven);
                    let key = unproven.filter(|_| out.code != 0);
                    return self.fail(key.unwrap_or("network.no_folder"));
                }
                let mut f = self.flight.take().unwrap();
                self.remember_browser(&mut f.request, &names);
                let unsaved = super::keyring::not_remembered(&f.request);
                let mut effects = completion(&f.request, None);
                effects.push(Effect::Shares {
                    uri: f.request.uri,
                    label: f.request.label,
                    names,
                    origin: f.request.origin,
                });
                effects.extend(unsaved);
                effects
            }
            _ => Vec::new(),
        }
    }
}

/// The card's sign-in invitation: a reason in muted ink, never an error, with the caret in Username.
pub const GUEST_EMPTY: &str = "network.guest_empty";

/// An SMB request that carries no credential of any kind, which is what a guest listing is.
fn guest(request: &Request) -> bool {
    flea::ui_logic_network_shares::protocols::scheme_of(&request.uri) == "smb"
        && !request.authenticated
        && request.password.is_empty()
        && !logic::credentialed(&request.uri)
}

impl Mounts {
    /// Ends the open that waited on the bridge, so its card hears `note` and the next open can start at once.
    pub fn bridge_failed(&mut self, generation: u64, note: &Note) -> Vec<Effect> {
        self.bridges.retain(|b| b.generation != generation);
        if generation != self.generation
            || !self
                .flight
                .as_ref()
                .is_some_and(|f| f.phase == Phase::Bridge)
        {
            return Vec::new();
        }
        let Some(f) = self.flight.take() else {
            return Vec::new();
        };
        let mut effects = completion(&f.request, Some(note.key));
        for effect in &mut effects {
            if let Effect::Completed {
                args,
                connect_failed,
                ..
            } = effect
            {
                *args = note.args.clone();
                *connect_failed = note.key != "network.another_opening";
            }
        }
        effects
    }
}
