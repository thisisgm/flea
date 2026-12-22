//! Deliver the two owned projections of a single backend filesystem reply.
use crate::{backend::Event, state::Shell};
use gpui::Context;

impl Shell {
    pub(super) fn filesystem_details(
        &mut self,
        side: usize,
        event: Event,
        cx: &mut Context<Self>,
    ) -> Event {
        match event {
            Event::FilesystemDetails { facts, class } => {
                self.list_details(
                    side,
                    crate::list::sizes::Reply::Filesystem {
                        path: facts.path.clone(),
                        class,
                    },
                    cx,
                );
                Event::Filesystem(facts)
            }
            event => event,
        }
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
        system: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = &self.panes[side] else {
            return;
        };
        let filesystem = &mut self.surfaces[side].filesystem;
        if host.pane.busy() && facts.path == host.pane.place() && facts.path != host.path {
            filesystem.stage(facts, system);
        } else if filesystem.answer(&host.path, facts, system) {
            cx.notify();
        }
    }
}
