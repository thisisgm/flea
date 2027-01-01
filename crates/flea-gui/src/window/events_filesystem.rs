//! Deliver the two owned projections of a single backend filesystem reply.
use crate::{backend::Event, state::Shell};
use gpui::Context;

impl Shell {
    pub(super) fn filesystem_details(
        &mut self,
        side: usize,
        event: Event,
        cx: &mut Context<Self>,
    ) -> (Event, Option<String>) {
        match event {
            Event::FilesystemDetails { facts, class } => {
                self.list_details(
                    side,
                    crate::list::sizes::Reply::Filesystem {
                        path: facts.path.clone(),
                        class: class.clone(),
                    },
                    cx,
                );
                (Event::Filesystem(facts), Some(class))
            }
            event => (event, None),
        }
    }

    pub(in crate::window) fn enter_filesystem(
        host: &mut crate::window::pane::PaneHost,
        filesystem: &mut crate::window::status::Filesystem,
    ) {
        if host.pane.busy() {
            filesystem.enter(&host.path);
            return;
        }
        filesystem.commit(&host.path, host.pane.list_requests);
        host.sizes
            .sync_path_class(&host.path, filesystem.accepted_class(&host.path));
    }
}

impl Shell {
    pub(super) fn filesystem_flags(&mut self, side: usize, event: Event) -> (Event, bool) {
        let (system, event) = match event {
            Event::FilesystemSystem { system, reply } => (system, *reply),
            event => (false, event),
        };
        self.quick_prepare_storage(side, &event);
        (event, system)
    }

    pub(super) fn filesystem_answer(
        &mut self,
        side: usize,
        facts: crate::backend::status::Filesystem,
        class: Option<String>,
        system: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let filesystem = &mut self.surfaces[side].filesystem;
        let first_landing = facts.path == host.path
            && filesystem.accepted_class(&host.path).is_none()
            && host.sizes.class().is_none();
        let reload_reply = facts.path == host.path
            && host.pane.swap.has_ready()
            && filesystem.requested_for_place(&host.pane);
        if host.pane.busy()
            && facts.path == host.pane.place()
            && (facts.path != host.path || first_landing || reload_reply)
        {
            filesystem.stage(host.pane.list_requests, facts, class, system);
        } else {
            let accepted = (!host.pane.busy()).then_some(class).flatten();
            let changed = filesystem.answer(&host.path, facts, accepted, system);
            let adopted = !host.pane.busy()
                && host
                    .sizes
                    .adopt_class(&host.path, filesystem.accepted_class(&host.path));
            if changed || adopted {
                cx.notify();
            }
        }
    }
}
