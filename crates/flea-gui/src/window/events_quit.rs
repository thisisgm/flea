//! Platform quit: every pane backend is told to end before the window lets go of it.
#[cfg(test)]
use crate::g2::device_rail::view::wait_writes_blocking;
use crate::{
    g2::device_rail::view::{teardown_rollbacks_with_writes, wait_writes_interactive},
    navigation::folder_state::{PendingWrites, CLOSE_WRITES},
    state::Shell,
};
use gpui::Context;
use std::time::Instant;

impl Shell {
    fn begin_state_writes(&mut self) -> Option<PendingWrites> {
        let until = Instant::now() + CLOSE_WRITES;
        let folder = self.begin_folder_state_flush();
        let settings = self.begin_stop_settings();
        PendingWrites::new(folder, settings, until)
    }

    /// Lands the folder and settings writes already queued before the window goes, both under one bound.
    #[cfg(test)]
    pub(crate) fn finish_state_writes(&mut self) {
        if let Some(writes) = self.begin_state_writes() {
            wait_writes_blocking(writes);
        }
        self.finish_folder_state_flush();
    }

    /// Lands closing state writes while cooperatively servicing registered unlock rollbacks.
    pub(crate) fn finish_state_writes_interactive(&mut self, cx: &mut Context<Self>) {
        if let Some(writes) = self.begin_state_writes() {
            wait_writes_interactive(writes, cx);
        }
        self.finish_folder_state_flush();
    }

    /// A quit can end the process before any window drops, so the children a drop would end are signalled here first.
    #[cfg(test)]
    pub(crate) fn quit(&mut self, cx: &mut Context<Self>) {
        self.quit_drain(cx);
    }

    /// Drains pending unlock rollbacks, state writes, and rail/pane children cooperatively within their bounds.
    pub(crate) fn quit_drain(&mut self, cx: &mut Context<Self>) {
        self.network_shutdown(cx);
        let unlock = self.unlock_shutdown(cx);
        let rail_slots = self
            .rail
            .as_ref()
            .map(|rail| {
                rail.devices
                    .update(cx, |source, _| source.take_for_shutdown())
            })
            .unwrap_or_default();
        let writes = self.stop_for_app_quit_without_wait();
        teardown_rollbacks_with_writes(unlock, writes, rail_slots);
        self.finish_folder_state_flush();
    }

    // Platform quit closes each backend's stdin and lets go of it, so its EOF cleanup outlives this process.
    #[cfg(test)]
    pub(crate) fn stop_for_app_quit(&mut self) {
        if let Some(writes) = self.stop_for_app_quit_without_wait() {
            wait_writes_blocking(writes);
        }
        self.finish_folder_state_flush();
    }

    fn stop_for_app_quit_without_wait(&mut self) -> Option<PendingWrites> {
        self.plugins.input = None;
        self.lifecycle.begin_close();
        self.stop_tabs();
        let writes = self.begin_state_writes();
        self.presentation.close();
        self._ipc_reader = None;
        self._locale_reader = None;
        self.locale_service = None;
        self._presentation_reader = None;
        self.presentation_service = None;
        self.deadlines = [None, None];
        self.dual_focus.retire.cancel();
        for host in self.panes.iter_mut().flatten() {
            if let Some(columns) = &mut host.columns {
                columns.timer = None;
            }
            host.transition = None;
            host.pane.swap.mark_shown(false, host.pane.now());
            host.reader = None;
            host.stopped = true;
            if let Some(backend) = host.backend.take() {
                backend.close_stdin();
            }
        }
        writes
    }
}

#[cfg(test)]
#[path = "events_quit_tests.rs"]
mod tests;
