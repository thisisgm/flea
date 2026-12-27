//! Sending to a discovered peer and reading the result from the pane backend.
use super::{cli, Act, AirDrop};
use crate::g2::send_share::seams::Wire;
use flea::i18n::I18n;

impl AirDrop {
    // A device leaf chosen: the backend runs the send as a job; nothing goes out while the radio is down.
    pub fn send(
        &mut self,
        wire: &dyn Wire,
        peer: &str,
        paths: &[String],
        menu_id: u64,
        i18n: &I18n,
    ) -> Vec<Act> {
        let stale = vec![Act::Say(i18n.tr("send.providers.menu_stale"), true)];
        let Some(name) = self
            .devices
            .iter()
            .find(|d| d.id == peer)
            .map(|d| d.name.clone())
        else {
            return stale;
        };
        if !self.radio_up() || paths.is_empty() {
            return stale;
        }
        self.next += 1;
        // A pane whose backend is gone cannot run the job, so its menu is out of date.
        if !wire.send(cli::send_line(self.next, peer, &name, paths, menu_id)) {
            return stale;
        }
        let said = cli::sending(i18n, &name, paths);
        self.sends.push((self.next, name));
        vec![Act::Say(said, false)]
    }

    // One backend line; only this window's own sends answer.
    pub fn backend_line(&mut self, text: &str, i18n: &I18n) -> Vec<Act> {
        let Some((id, code, reason)) = cli::sent(text) else {
            return Vec::new();
        };
        let Some(at) = self.sends.iter().position(|(request, _)| *request == id) else {
            return Vec::new();
        };
        let (_, peer) = self.sends.remove(at);
        cli::sent_said(i18n, &peer, &code, &reason)
            .map_or_else(Vec::new, |said| vec![Act::Say(said, code != "delivered")])
    }
}
