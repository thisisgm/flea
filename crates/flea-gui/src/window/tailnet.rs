//! A Tailnet machine's row: what opening it, its terminal and its other actions do in this window.
use crate::{
    g2::{
        plugins::tailnet::{live, Live, Peer},
        rail_places::producer::Choice,
    },
    state::Shell,
};
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::builtin::TAILSCALE;
use flea::ui_logic_rail_places::rail::{RailEntry, Square};
use gpui::{ClipboardItem, Context, Window};
use std::time::Duration;

/// How long an open waits for Tailscale to say the machine is online; the plugin owner gives up on it after three seconds.
const LIVE_WAIT: Duration = Duration::from_secs(5);

impl Shell {
    /// Return or a click on the row: an online machine mounts as a remote Favorite does, an offline one only says so.
    pub(crate) fn tailnet_activate(
        &mut self,
        side: usize,
        row: &RailEntry,
        choice: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.plugins.tailnet_checks[side] = None;
        if row.square == Square::Off {
            return self.tailnet_offline(side, &row.label, cx);
        }
        self.claim_network_open(side, choice, window, cx);
        self.tailnet_open(side, row, &row.uri, true, window, cx);
    }

    pub(super) fn tailnet_offline(&mut self, side: usize, label: &str, cx: &mut Context<Self>) {
        let text = self.locale.catalog.tr_args("tailnet.offline", &[label]);
        self.opener_say(side, text, false, cx);
    }

    /// Mounts one of this machine's own addresses. The rows may be minutes old, and with Tailscale down its addresses lead
    /// anywhere, so an SFTP open asks again first and ssh may meet the machine only on that answer. `auto` is false where the
    /// person named the protocol; otherwise a machine that answers on SMB alone opens over SMB.
    pub(super) fn tailnet_open(
        &mut self,
        side: usize,
        row: &RailEntry,
        uri: &str,
        auto: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let entry = RailEntry {
            path: uri.to_owned(),
            ..row.clone()
        };
        let peer = self.plugins.tailnet.get(&row.id);
        if peer.is_none_or(|peer| peer.sftp != uri) {
            return self.favourite_remote_activate(side, &entry, window, cx);
        }
        self.ensure_network(window, cx);
        let origin = self.network_origin(side);
        self.bind_rail_network_open(Some(origin), None);
        let Some(generation) = self
            .network()
            .map(|network| network.service.clone())
            .map(|service| service.read(cx).mounts.generation)
        else {
            return;
        };
        let answer = self.plugins.host.clone().and_then(|host| {
            let mut section = vec![("op".into(), Json::Str("section".into()))];
            if auto {
                section.push(("opening".into(), Json::Str(row.id.clone())));
            }
            let section = Json::Obj(section);
            host.update(cx, |host, cx| host.request_wait(TAILSCALE, section, cx))
        });
        self.plugins.tailnet_checks[side] = Some(cx.spawn_in(window, async move |this, cx| {
            let late = cx.background_executor().timer(LIVE_WAIT);
            let answer = match answer {
                Some(answer) => {
                    futures_lite::future::or(async { answer.recv().await.ok() }, async {
                        late.await;
                        None
                    })
                    .await
                }
                None => None,
            };
            let message = answer.filter(|answer| answer.ok).map(|a| a.message);
            let state = live(message.as_ref(), &entry.id, &entry.path);
            let _ = this.update(cx, |shell, cx| {
                shell.plugins.tailnet_checks[side] = None;
                shell.tailnet_checked(side, origin, generation, &entry, state, cx)
            });
        }));
    }

    /// Tailscale has answered for a waiting open, which a newer place or mount in this pane has ended meanwhile.
    fn tailnet_checked(
        &mut self,
        side: usize,
        origin: u64,
        generation: u64,
        entry: &RailEntry,
        state: Live,
        cx: &mut Context<Self>,
    ) {
        if !self.network_awaits(origin, generation, cx) {
            return self.drop_rail_network_open(origin);
        }
        let identities = match state {
            Live::Proven(identities) => identities,
            Live::Unproven => Vec::new(),
            Live::SmbAlone(smb) => {
                let entry = RailEntry {
                    path: smb,
                    ..entry.clone()
                };
                return self.remote_mount(origin, &entry, Vec::new(), cx);
            }
            Live::Offline => {
                self.drop_rail_network_open(origin);
                return self.tailnet_offline(side, &entry.label, cx);
            }
        };
        self.remote_mount(origin, entry, identities, cx);
    }

    /// flea --terminal-ssh over the machine's one ssh argument; it shares the pane's single terminal lane.
    pub(super) fn tailnet_terminal(
        &mut self,
        side: usize,
        peer: &Peer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let failed = self
            .locale
            .catalog
            .tr_args("tailnet.ssh_failed", &[&peer.label]);
        self.launch_terminal(side, "--terminal-ssh", peer.ssh.clone(), failed, window, cx);
    }

    pub(super) fn tailnet_copy(&mut self, side: usize, text: &str, cx: &mut Context<Self>) {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(text.to_owned()),
        );
        let said = self
            .locale
            .catalog
            .tr_args("jobs.done.clip_copied", &[text]);
        self.opener_say(side, said, false, cx);
    }

    /// The row's address joins Favorites under the machine's own name.
    pub(super) fn tailnet_favourite(
        &mut self,
        row: &RailEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let record = Json::Obj(vec![
            ("path".into(), Json::Str(row.uri.clone())),
            ("label".into(), Json::Str(row.label.clone())),
        ]);
        let operation = Json::Obj(vec![
            ("op".into(), Json::Str("add".into())),
            ("record".into(), record),
        ]);
        self.settings_favourite(operation, window, cx);
    }

    /// Every window asks the section again now, whatever its timer says.
    pub(super) fn tailnet_refresh(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = self.plugins.host.clone() {
            host.update(cx, |host, cx| {
                host.wake_tailnet();
                cx.notify();
            });
        }
    }
}
