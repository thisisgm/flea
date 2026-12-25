use super::{seams::Wire, ProviderSend};
use flea::i18n::I18n;
use flea::ui_logic_context_menus::{build::Peer, refresh::Settled};
use flea::ui_logic_send_share::{localsend, providers::Role, wire};
use std::collections::HashMap;

impl ProviderSend {
    /// A card look reports a missing CLI or a dead pipe as an answered refusal.
    pub fn scan_localsend_for_card(&mut self, wire: &dyn Wire, i18n: &I18n) {
        if self.localsend_checking() {
            return;
        }
        if !self.row_on(Role::LocalSend) || self.facts.localsend_command.is_empty() {
            let note = if self.row_on(Role::LocalSend) {
                localsend::missing(
                    i18n,
                    (!self.facts.localsend_reason.is_empty())
                        .then_some(self.facts.localsend_reason.as_str()),
                )
            } else {
                i18n.tr("send.providers.menu_stale")
            };
            self.fail_localsend(note);
            return;
        }
        self.ls_reason.clear();
        self.ls_code.clear();
        let id = self.request_id();
        if wire.send(wire::peers_line(id)) {
            self.ls_asking = Some(id);
            self.ls_waiting = false;
        } else {
            self.fail_localsend(i18n.tr("send.providers.unfinished"));
        }
    }

    fn fail_localsend(&mut self, note: String) {
        self.ls_asking = None;
        self.ls_waiting = false;
        self.ls_asked_at_ms = None;
        self.ls_code = localsend::FAILED.into();
        self.ls_reason = note;
        self.ls_addresses.clear();
        self.ls_settled = Some(Settled {
            localsend_installed: true,
            ..Settled::default()
        });
    }

    pub(super) fn refresh_localsend(&mut self, wire: &dyn Wire, now_ms: u64) {
        if !self.row_on(Role::LocalSend) || self.facts.localsend_command.is_empty() {
            self.clear_localsend();
            return;
        }
        if self.localsend_checking() {
            self.ls_waiting = true;
        } else if localsend::should_refresh(true, false, self.ls_asked_at_ms, now_ms) {
            let id = self.request_id();
            if wire.send(wire::peers_line(id)) {
                self.ls_asking = Some(id);
            }
        }
    }

    pub(super) fn clear_localsend(&mut self) {
        self.ls_settled = None;
        self.ls_addresses.clear();
        self.ls_asked_at_ms = None;
        self.ls_waiting = false;
        self.ls_code.clear();
        self.ls_reason.clear();
    }

    pub(super) fn finish_localsend(
        &mut self,
        id: u64,
        peers: Vec<wire::Discovered>,
        code: String,
        reason: String,
        now_ms: u64,
    ) {
        if self.ls_asking != Some(id) {
            return;
        }
        self.ls_asking = None;
        if !self.row_on(Role::LocalSend) || self.facts.localsend_command.is_empty() {
            self.clear_localsend();
            return;
        }
        self.ls_asked_at_ms = localsend::should_cache(&code).then_some(now_ms);
        self.builds.set(self.builds.get() + 1);
        self.ls_addresses.clear();
        let mut counts = HashMap::new();
        for peer in &peers {
            *counts.entry(peer.name.as_str()).or_insert(0) += 1;
        }
        let mut rows = Vec::with_capacity(peers.len());
        for peer in &peers {
            let id = if peer.address.is_empty() {
                format!("name:{}", peer.name)
            } else {
                format!("ip:{}", peer.address)
            };
            if self.ls_addresses.contains_key(&id) {
                continue;
            }
            let label = if counts[peer.name.as_str()] > 1 && !peer.address.is_empty() {
                format!("{} ({})", peer.name, peer.address)
            } else {
                peer.name.clone()
            };
            self.ls_addresses
                .insert(id.clone(), (peer.name.clone(), peer.address.clone()));
            rows.push(Peer { id, label });
        }
        self.ls_settled = Some(Settled {
            localsend_installed: true,
            localsend_peers: rows,
            ..Settled::default()
        });
        self.ls_code = code;
        self.ls_reason = reason;
    }

    pub(super) fn localsend_followup(&mut self, wire: &dyn Wire, now_ms: u64) {
        if !self.localsend_checking() && std::mem::take(&mut self.ls_waiting) && self.menu_open {
            self.refresh_localsend(wire, now_ms);
        }
    }
}
