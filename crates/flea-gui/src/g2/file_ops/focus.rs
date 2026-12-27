//! The active overlay mount releases its keyboard before a queued modal acquires it.
use super::{host::Overlay, press::Press};
use crate::state::Shell;
use flea::ui_logic_file_ops::jobs::Action;
use gpui::{App, Context, Entity, Window};

impl Shell {
    pub(crate) fn stop_job_target(&self, cx: &App) -> Option<(&Entity<Overlay>, u64)> {
        if self
            .overlay
            .as_ref()
            .is_some_and(|view| view.read(cx).modal(cx))
        {
            return None;
        }
        [self.focus_side, 1 - self.focus_side]
            .into_iter()
            .filter_map(|side| self.operations.views[side].as_ref())
            .find_map(|view| {
                let model = &view.read(cx).model;
                if model.open() {
                    return None;
                }
                model.oldest_cancellable_running_job().map(|id| (view, id))
            })
    }

    pub(crate) fn confirm_stop_job(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((view, id)) = self.stop_job_target(cx) else {
            return;
        };
        let view = view.clone();
        view.update(cx, |overlay, cx| {
            overlay
                .model
                .press(&overlay.catalog, Press::Job(id, Action::Cancel));
            overlay.schedule(cx);
        });
        self.show_operation(&view, cx);
        self.focus_operation_mount(window, cx);
    }

    pub(crate) fn focus_operation_mount(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = self
            .overlay
            .as_ref()
            .filter(|view| Entity::read(view, cx).modal(cx))
            .cloned();
        if self.operations.focus_owner == next {
            return;
        }
        if let Some(previous) = self.operations.focus_owner.take() {
            previous.update(cx, |overlay, cx| overlay.release_mount_focus(window, cx));
        }
        if let Some(view) = &next {
            self.cancel_pending_input();
            view.update(cx, |overlay, cx| overlay.acquire_mount_focus(window, cx));
        }
        self.operations.focus_owner = next;
    }
}
