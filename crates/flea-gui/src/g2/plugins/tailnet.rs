//! What the app knows of the Tailnet section: its machines, and whether anything is worth asking again.
use flea::{
    jsondoc::Json,
    tailnet_address::{tailscale_v4, tailscale_v6},
    ui_logic_plugin_settings::{
        builtin::TAILSCALE,
        schema::Value,
        wire::{Plugin, Source},
    },
    ui_logic_rail_places::rail::{Kind, RailEntry},
};
use std::{collections::HashMap, sync::Arc};

/// One machine as the section answer describes it, matched to its rail row by id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Peer {
    pub id: String,
    pub label: String,
    pub dns: String,
    pub ip: String,
    pub ip6: String,
    pub online: bool,
    pub taildrop: String,
    pub sftp: String,
    pub smb: String,
    pub ssh: String,
}

pub(crate) type Peers = Arc<HashMap<String, Peer>>;

impl Peer {
    // Sample input: {"id":"n1","label":"nas","dns":"nas.tail.ts.net","ip":"100.64.0.7","online":true,...}
    fn read(row: &Json) -> Option<Self> {
        let text = |key: &str| {
            row.get(key)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let peer = Peer {
            id: text("id"),
            label: text("label"),
            dns: text("dns"),
            ip: text("ip"),
            ip6: text("ip6"),
            online: row.get("online").and_then(Json::as_bool) == Some(true),
            taildrop: text("taildropTarget"),
            sftp: text("sftpUri"),
            smb: text("smbUri"),
            ssh: text("sshTarget"),
        };
        (!peer.id.is_empty()).then_some(peer)
    }

    /// How ssh names this machine when it has never met it: its host, then a Tailscale address WireGuard already proved.
    // Sample output: ["nas.tail.ts.net (100.64.0.7)", "nas.tail.ts.net (fd7a:115c:a1e0::7)"]
    fn identities(&self) -> Vec<String> {
        let host = if self.dns.is_empty() {
            &self.ip
        } else {
            &self.dns
        };
        [&self.ip, &self.ip6]
            .into_iter()
            .filter(|address| self.online && (tailscale_v4(address) || tailscale_v6(address)))
            .map(|address| format!("{host} ({address})"))
            .collect()
    }
}

/// What a section answer asked for at the moment of an open says about that one machine.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Live {
    /// Online now at this address, so ssh may meet it for the first time under these names.
    Proven(Vec<String>),
    /// Online, with nothing listening for SSH and file sharing on: this is its SMB address.
    SmbAlone(String),
    /// Tailscale answered and the machine is not online.
    Offline,
    /// Nothing answered, or not about this address: a key ssh already knows still opens it, a new one does not.
    Unproven,
}

/// Reads the answer to a question asked after the open, never the rows a window has been showing.
pub(crate) fn live(answer: Option<&Json>, id: &str, sftp: &str) -> Live {
    let Some(answer) = answer else {
        return Live::Unproven;
    };
    let said = |key: &str| answer.get(key).and_then(Json::as_bool) == Some(true);
    // An idle answer never asked Tailscale, and an unread one heard nothing usable back.
    let Some(peers) = answer
        .get("peers")
        .and_then(Json::as_array)
        .filter(|_| !said("idle") && !said("unread"))
    else {
        return Live::Unproven;
    };
    let peer = peers.iter().filter_map(Peer::read).find(|p| p.id == id);
    match peer.filter(|peer| peer.online) {
        None => Live::Offline,
        Some(peer)
            if peer.sftp == sftp && answer.get("smbAlone").and_then(Json::as_str) == Some(id) =>
        {
            Live::SmbAlone(peer.smb)
        }
        Some(peer) if peer.sftp == sftp => Live::Proven(peer.identities()),
        Some(_) => Live::Unproven,
    }
}

/// Whether this rail row is one of the built-in Tailnet section's machines.
pub(crate) fn owns(entry: &RailEntry) -> bool {
    entry.kind == Kind::PluginRow && entry.section == TAILSCALE
}

/// The host's half: idle asks nothing at all, and an epoch tells every window its last answer is out of date.
#[derive(Default)]
pub(crate) struct Tailnet {
    pub peers: Peers,
    idle: bool,
    epoch: u64,
    // The oldest question whose answer still counts.
    newest: u64,
}

impl Tailnet {
    pub fn idle(&self) -> bool {
        self.idle
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Nothing is asked until the startup scan says a section can be drawn, so a stock session starts no process.
    pub fn rest(&mut self) {
        self.idle = true;
    }

    /// A setting changed, the plugin was switched or a refresh was asked for: every window asks again now.
    /// `asked` is the last question already sent, whose answer describes what was true before.
    pub fn wake(&mut self, asked: u64) {
        self.idle = false;
        self.epoch += 1;
        self.outdate(asked);
    }

    fn outdate(&mut self, asked: u64) {
        self.newest = self.newest.max(asked.saturating_add(1));
    }

    /// A section answer; false for one a later answer, a wake or a clear already replaced.
    pub fn heard(&mut self, id: u64, message: &Json) -> bool {
        if id < self.newest {
            return false;
        }
        self.newest = id;
        self.idle = message.get("idle").and_then(Json::as_bool) == Some(true);
        let peers = message.get("peers").and_then(Json::as_array);
        self.peers = Arc::new(
            peers
                .unwrap_or_default()
                .iter()
                .filter_map(Peer::read)
                .map(|peer| (peer.id.clone(), peer))
                .collect(),
        );
        true
    }

    /// The plugin was switched off, replaced or lost its host.
    pub fn clear(&mut self, asked: u64) {
        self.peers = Peers::default();
        self.outdate(asked);
    }
}

/// Whether the section could draw anything: the plugin on, its section shown and Tailscale on this computer.
pub(super) fn wanted(plugins: &[Plugin], installed: fn() -> bool) -> bool {
    let shown = |plugin: &Plugin| {
        plugin
            .settings
            .iter()
            .any(|(key, value)| key == "showInSidebar" && *value == Value::Bool(true))
    };
    plugins
        .iter()
        .any(|p| p.manifest.id == TAILSCALE && p.source == Source::Builtin && p.enabled && shown(p))
        && installed()
}

#[cfg(not(test))]
pub(super) fn installed() -> bool {
    flea::runtime_program::find("tailscale".as_ref()).is_some()
}

#[cfg(test)]
#[path = "tailnet_tests.rs"]
mod tests;
