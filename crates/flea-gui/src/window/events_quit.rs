//! Platform quit: every pane backend is told to end before the window lets go of it.
use crate::{navigation::folder_state::CLOSE_WRITES, state::Shell};
use gpui::Context;
use std::time::Instant;

impl Shell {
    /// Lands the folder and settings writes already queued before the window goes, both under one bound.
    pub(crate) fn finish_state_writes(&mut self) {
        let until = Instant::now() + CLOSE_WRITES;
        self.flush_folder_state(until);
        self.stop_settings(until);
    }

    /// A quit can end the process before any window drops, so the children a drop would end are signalled here first.
    #[cfg(test)]
    pub(crate) fn quit(&mut self, cx: &mut Context<Self>) {
        if let Some(drain) = self.quit_drain(cx) {
            cx.spawn(async move |_, _| drain.run().await).detach();
        }
    }

    /// Returns any bounded unlock-rollback drain so app quit polls pending unmount-and-lock cleanup directly before exiting.
    pub(crate) fn quit_drain(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<crate::g2::device_rail::view::RollbackDrain> {
        self.network_shutdown(cx);
        let unlock = self.unlock_shutdown(cx);
        if let Some(rail) = &self.rail {
            rail.devices.update(cx, |source, _| source.stop());
        }
        self.stop_for_app_quit();
        unlock
    }

    // Platform quit closes each backend's stdin and lets go of it, so its EOF cleanup outlives this process.
    pub(crate) fn stop_for_app_quit(&mut self) {
        self.plugins.input = None;
        self.lifecycle.begin_close();
        self.stop_tabs();
        self.finish_state_writes();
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
    }
}

#[cfg(test)]
#[path = "events_quit_tests.rs"]
mod tests;
