#[cfg(not(test))]
use super::Backend;
use super::{Context, Failure, PaneHost, Shell, Window};
use crate::window::{first_frame::FirstFrame, startup_work::StartingPane};

#[cfg(test)]
use super::constructor_fixture;

impl Shell {
    pub(crate) fn start_pane(&mut self, side: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.start_pane_with(side, None, window, cx);
    }

    pub(super) fn start_pane_with(
        &mut self,
        side: usize,
        early: Option<StartingPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panes[side].is_some() || !self.lifecycle.attach(side) {
            return;
        }
        let height = self.seam.viewport().map_or_else(
            || {
                self.geometry(window)
                    .content_height(self.view, self.slots.strip_height_for(side))
            },
            |viewport| f32::from(viewport.height),
        );
        let typeface = cx
            .try_global::<crate::presentation::Fonts>()
            .map(|fonts| fonts.typeface(&self.launch.settings.data))
            .unwrap_or_else(crate::list::Typeface::omarchy_default);
        let mut host = PaneHost::with_typeface(
            self.launch.paths[side].clone(),
            self.launch.select[side].clone(),
            height,
            &self.locale,
            typeface,
        );
        self.configure_settings_pane(&mut host, cx);
        host.list.borrow_mut().view.stored =
            crate::list::columns::StoredWidths::from_settings(&self.launch.settings.data);
        host.pane.use_executor(cx.background_executor().clone());
        // One folder memory per window: both panes read and write the same maps.
        let (folders, writer) = match self.panes.iter().flatten().next() {
            Some(other) => (other.nav.folders.clone(), other.nav.writer.clone()),
            None => (
                std::rc::Rc::new(std::cell::RefCell::new(
                    crate::navigation::folder_state::Folders::from_settings(
                        &self.launch.settings.data,
                        self.launch.settings.newest.clone(),
                    ),
                )),
                std::rc::Rc::new(std::cell::RefCell::new(
                    crate::navigation::folder_state::Writer::live(),
                )),
            ),
        };
        host.nav = crate::navigation::Navigator::new(folders, writer);
        let mut rest = self.take_rest(side);
        if let Some(rest) = &mut rest {
            rest.before_listing(&mut host);
            host.input.owner_tab = self.active_tab_identity(side);
        }
        let mut listing = self.strip.start_listing(&mut host, side, self.focus_side);
        if let Some(rest) = rest {
            rest.after_listing(&mut host, &mut listing);
        }
        let early = early.and_then(|starting| starting.adopt(&mut listing));
        if let Some(pending) = &mut host.pane.swap.pending {
            pending.first = listing.first;
        }
        // Pane.qml selects the asked row on load: the first landing selects and reveals it.
        host.nav.pending_select = host.select.clone();
        #[cfg(test)]
        let started = early.unwrap_or_else(|| constructor_fixture::start_backend(&listing, cx));
        #[cfg(not(test))]
        let started = early.unwrap_or_else(|| Backend::start_listing(&listing));
        match started {
            Ok(backend) => {
                host.reader = Some(Self::backend_reader(
                    side,
                    &mut host,
                    backend.replies.clone(),
                    window,
                    cx,
                ));
                // Each backend watches the clipboard from its start, as Backend.qml does.
                self.clipboard.board.watch(
                    side as u64,
                    &crate::g2::file_clipboard::join::PaneWire(Some(&backend)),
                );
                #[cfg(not(test))]
                self.surfaces[side].filesystem.note_requested(&host.pane);
                host.backend = Some(backend);
            }
            Err(error) => {
                host.stopped = true;
                // The pane draws its error state, a completed surface, as a failed backend event does.
                if host.pane.fail("backend", "", "", 0, host.pane.now()) {
                    self.surfaces[side].refuse(crate::window::surfaces::Refusal {
                        operation: "backend".into(),
                        message: String::new(),
                        mode: 0,
                    });
                }
                host.changed(&self.locale);
                host.record_error(
                    Failure {
                        key: "window.backend_reader",
                        detail: error.to_string(),
                    },
                    &self.locale,
                );
                self.lifecycle.drained(side);
            }
        }
        host.list
            .borrow()
            .pictures
            .start_presented(self.first_frame == FirstFrame::Presented);
        self.panes[side] = Some(host);
        #[cfg(not(test))]
        if self.first_frame == FirstFrame::Presented {
            self.archive_ask_formats(side, cx);
        }
        self.arm_transition(side, window, cx);
        self.arm_listing_wait(side, window, cx);
    }
}
