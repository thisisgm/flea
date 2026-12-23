//! Files released on a Tailnet machine in the rail go out as one Taildrop send with its own outcome.
use super::sends::Sends;
use crate::{g2::plugins::tailnet::Peer, state::Shell};
use flea::ui_logic_send_share::share;
use gpui::Context;

/// The blocking sender behind a drop; a test window never starts one unless it sets its own.
pub(crate) struct TaildropSender(pub fn(&[String], &Sends) -> bool);

impl Default for TaildropSender {
    fn default() -> Self {
        #[cfg(not(test))]
        return Self(|argv, sends| sends.send(argv));
        #[cfg(test)]
        return Self(|_, _| false);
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
        let subject = share::taildrop_subject(&catalog, &paths);
        let sending = share::taildrop_sending(&catalog, &peer.label, &subject);
        let sent = share::taildrop_sent(&catalog, &peer.label, &subject);
        let failed = share::taildrop_failed(&catalog, &peer.label, &subject);
        let mut argv = vec![
            flea::taildrop_send::GUI_SENDER.to_owned(),
            peer.taildrop.clone(),
        ];
        let send = self.plugins.taildrop.0;
        let sends = self.menu.providers.sends.clone();
        cx.spawn(async move |this, cx| {
            let (paths, files) = cx
                .background_executor()
                .spawn(async move {
                    let files = all_files(&paths);
                    (paths, files)
                })
                .await;
            let said = if files {
                (sending, false)
            } else {
                (catalog.tr("tailnet.drop.files_only"), true)
            };
            let _ = this.update(cx, |shell, cx| shell.opener_say(side, said.0, said.1, cx));
            if !files {
                return;
            }
            argv.extend(paths);
            // A send may run for minutes, so it holds a thread of its own and never an executor's.
            let (done, outcome) = async_channel::bounded(1);
            std::thread::spawn(move || {
                let _ = done.send_blocking(send(&argv, &sends));
            });
            let ok = outcome.recv().await == Ok(true);
            let line = if ok { sent } else { failed };
            let _ = this.update(cx, |shell, cx| shell.opener_say(side, line, !ok, cx));
        })
        .detach();
    }
}
