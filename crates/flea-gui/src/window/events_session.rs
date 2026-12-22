use crate::{backend::Failure, pane::swap::Generation, state::Shell};
use flea::protocol::Reply;
use gpui::{Context, Window};

impl Shell {
    pub(super) fn receive_search_session(
        &mut self,
        side: usize,
        generation: usize,
        reply: Reply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let generation = Generation::from_wire(generation as u64);
        if host.search_reply_dropped(generation, &reply, &self.locale) {
            return;
        }
        match host
            .pane
            .receive_session(reply, generation, host.pane.now())
        {
            Ok(true) => {
                host.search.rows_generation = generation;
                host.changed(&self.locale);
                self.surfaces[side].filesystem.enter(&host.path);
                let name = self.locale.catalog.tr("places.row.recent");
                self.path_labels[side] = crate::window::recent::path_label(host, &name);
                self.seam.rows(&host.pane);
                self.settle_dual(window, cx);
                cx.notify();
            }
            Ok(false) => {}
            Err(key) => host.record_error(
                Failure {
                    key: "window.backend_protocol",
                    detail: self.locale.catalog.tr(&key),
                },
                &self.locale,
            ),
        }
        self.opener_row_ready(side, window, cx);
        self.ipc_listing_answered(side, window, cx);
        self.search_rows_landed(side, window, cx);
        self.search_landed(side, false, window, cx);
    }
}
