//! Taildrop sends from both the context menu and rail drag-and-drop go through one backend send job.
use super::{
    join::Pipe,
    seams::{Action, Wire},
    ProviderSend,
};
use crate::{g2::plugins::tailnet::Peer, state::Shell};
use flea::i18n::I18n;
use flea::ui_logic_send_share::{providers::Role, share, wire, Send};
use gpui::Context;

impl ProviderSend {
    // The menu chose a Taildrop peer: batch all selected files into one backend job; stale picks refuse.
    pub fn send_taildrop(
        &mut self,
        wire: &dyn Wire,
        peer_id: &str,
        paths: &[String],
        menu_id: u64,
        i18n: &I18n,
    ) -> Vec<Action> {
        if !self.row_on(Role::Tailscale) {
            return vec![Action::Say(i18n.tr("send.providers.menu_stale"), true)];
        }
        if paths.is_empty() || !paths.iter().all(|path| path.starts_with('/')) {
            return vec![Action::Say(i18n.tr("send.providers.menu_stale"), true)];
        }
        let Some(label) = self
            .td_peers
            .iter()
            .find(|peer| peer.id == peer_id)
            .map(|peer| peer.label.clone())
        else {
            return vec![Action::Say(
                share::taildrop_refusal(i18n, &self.td_code, &self.td_reason),
                true,
            )];
        };
        if self.send_command.is_empty() || self.td_checking {
            return vec![Action::Say(
                share::taildrop_refusal(i18n, &self.td_code, &self.td_reason),
                true,
            )];
        }
        let Some(address) = self.td_addresses.get(peer_id).cloned() else {
            return vec![Action::Say(
                share::taildrop_refusal(i18n, &self.td_code, &self.td_reason),
                true,
            )];
        };
        self.send_taildrop_direct(wire, &address, &label, paths, menu_id, i18n)
    }

    // Direct Taildrop dispatch (used by context menu after validation and by rail drag-and-drop).
    pub fn send_taildrop_direct(
        &mut self,
        wire: &dyn Wire,
        address: &str,
        label: &str,
        paths: &[String],
        menu_id: u64,
        i18n: &I18n,
    ) -> Vec<Action> {
        let id = self.request_id();
        let subject = share::taildrop_subject(i18n, paths);
        if !wire.send(wire::taildrop_send_line(id, address, label, paths, menu_id)) {
            return vec![Action::Say(
                share::taildrop_failed(i18n, label, &subject),
                true,
            )];
        }
        self.td_sends.push(Send::new(id, label, paths));
        vec![Action::Say(
            share::taildrop_sending(i18n, label, &subject),
            false,
        )]
    }
}

// Taildrop carries regular files; a link counts as what it leads to.
fn all_files(paths: &[String]) -> bool {
    let regular = |path: &String| {
        std::fs::metadata(flea::bytename::view(path)).is_ok_and(|facts| facts.is_file())
    };
    !paths.is_empty() && paths.iter().all(regular)
}

impl Shell {
    pub(crate) fn taildrop_files(
        &mut self,
        side: usize,
        peer: &Peer,
        paths: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let catalog = self.locale.catalog.clone();
        let address = peer.taildrop.clone();
        let label = peer.label.clone();
        cx.spawn(async move |this, cx| {
            let (paths, files) = cx
                .background_executor()
                .spawn(async move {
                    let files = all_files(&paths);
                    (paths, files)
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                if !files {
                    shell.opener_say(side, catalog.tr("tailnet.drop.files_only"), true, cx);
                    return;
                }
                let backend = shell
                    .panes
                    .get(side)
                    .and_then(Option::as_ref)
                    .and_then(|host| host.backend.as_ref());
                let actions = shell.menu.providers.sides[side].send_taildrop_direct(
                    &Pipe(backend),
                    &address,
                    &label,
                    &paths,
                    0,
                    &catalog,
                );
                for action in actions {
                    if let Action::Say(text, error) = action {
                        shell.opener_say(side, text, error, cx);
                    }
                }
            });
        })
        .detach();
    }
}
