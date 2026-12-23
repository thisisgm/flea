//! The menu over a Tailnet row, built from what Tailscale last said about that machine.
use crate::{
    g2::plugins::tailnet::{owns, Peer},
    state::Shell,
};
use flea::ui_logic_context_menus::{entry::Text, Entry};
use flea::ui_logic_rail_places::rail::RailEntry;
use gpui::{Context, Window};

const OPEN: &str = "tailnet.open";
const SFTP: &str = "tailnet.sftp";
const SMB: &str = "tailnet.smb";
const SSH: &str = "tailnet.ssh";
const COPY_IP: &str = "tailnet.copyIp";
const COPY_HOST: &str = "tailnet.copyHost";
const FAVOURITE: &str = "tailnet.favourite";
const REFRESH: &str = "tailnet.refresh";

// An offline machine keeps Open, which says why nothing happens, and the rows that need no connection.
fn entries(peer: &Peer) -> Vec<Entry> {
    let row = |id: &'static str, key, glyph| Entry::row(id, Text::Key(key), glyph);
    let mut out = vec![row(OPEN, "menu.row.open", "folder-open")];
    if peer.online {
        out.push(row(SFTP, "tailnet.menu.sftp", "server"));
        out.push(row(SMB, "tailnet.menu.smb", "network"));
        out.push(row(SSH, "tailnet.menu.ssh", "terminal"));
    }
    out.push(Entry::separator());
    if !peer.ip.is_empty() {
        out.push(row(COPY_IP, "tailnet.menu.copy_ip", "copy"));
    }
    if !peer.dns.is_empty() {
        out.push(row(COPY_HOST, "tailnet.menu.copy_host", "copy"));
    }
    out.push(row(FAVOURITE, "menu.row.add_favourite", "star"));
    out.push(Entry::separator());
    out.push(row(REFRESH, "tailnet.menu.refresh", "undo"));
    out
}

impl Shell {
    /// None for any other rail row, and for a machine that has left the Tailnet since the row was drawn.
    pub(crate) fn tailnet_menu(&self, entry: &RailEntry) -> Option<(String, Vec<Entry>)> {
        let peer = self
            .plugins
            .tailnet
            .get(&entry.id)
            .filter(|_| owns(entry))?;
        Some((format!("tailnet:{}", peer.id), entries(peer)))
    }

    /// Runs a chosen row; false when the menu was not a Tailnet row's.
    pub(crate) fn tailnet_choice(
        &mut self,
        side: usize,
        action: &str,
        entry: &RailEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let peer = self.plugins.tailnet.get(&entry.id).cloned();
        let Some(peer) = peer.filter(|_| owns(entry)) else {
            return false;
        };
        let uri = match action {
            OPEN => &entry.uri,
            SFTP => &peer.sftp,
            SMB => &peer.smb,
            SSH => {
                self.tailnet_terminal(side, &peer, window, cx);
                return true;
            }
            COPY_IP => {
                self.tailnet_copy(side, &peer.ip, cx);
                return true;
            }
            COPY_HOST => {
                self.tailnet_copy(side, &peer.dns, cx);
                return true;
            }
            FAVOURITE => {
                self.tailnet_favourite(entry, window, cx);
                return true;
            }
            REFRESH => {
                self.tailnet_refresh(cx);
                return true;
            }
            _ => return false,
        };
        // An older open gives up the keyboard and any waiting Tailnet check, even when this row is offline.
        self.place_chosen(side, false);
        if peer.online {
            self.tailnet_open(side, entry, uri, action == OPEN, window, cx);
        } else {
            self.tailnet_offline(side, &peer.label, cx);
        }
        true
    }
}
