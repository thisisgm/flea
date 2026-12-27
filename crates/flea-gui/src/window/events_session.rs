use crate::{
    backend::{Event, Failure},
    pane::swap::Generation,
    state::Shell,
};
use flea::protocol::Reply;
use gpui::{Context, Window};

impl Shell {
    pub(super) fn route_search_session(
        &mut self,
        side: usize,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (generation, reply, count) = match event {
            Event::Session { generation, reply } => (generation, reply, None),
            Event::ContentsRefresh {
                generation,
                reply,
                count,
            } => (generation, reply, Some(count)),
            _ => unreachable!("only a search session reply reaches this handler"),
        };
        let generation = Generation::from_wire(generation as u64);
        self.receive_search_session(side, generation, reply, count, window, cx);
    }

    pub(in crate::window) fn receive_search_session(
        &mut self,
        side: usize,
        generation: Generation,
        reply: Reply,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        if host.search_reply_dropped(generation, &reply, count.is_some(), &self.locale) {
            return;
        }
        let Some(reply) = host.search_rows_to_publish(reply) else {
            return;
        };
        match host
            .pane
            .receive_session_window(reply, generation, count, host.pane.now())
        {
            Ok(true) => {
                host.anchor_published_search_rows();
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
