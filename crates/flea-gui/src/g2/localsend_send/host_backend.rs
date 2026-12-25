//! Backend ownership for the LocalSend card.
use crate::state::Shell;
use gpui::Context;

impl Shell {
    pub(crate) fn localsend_backend_gone(&mut self, side: usize, cx: &mut Context<Self>) {
        if !self.localsend_showing() || self.menu.providers.localsend.model.side != side {
            return;
        }
        let _ = self.menu.providers.localsend.model.backend_gone();
        self.localsend_retire(cx);
    }

    pub(super) fn has_backend(&self, side: usize) -> bool {
        self.panes
            .get(side)
            .is_some_and(|host| host.as_ref().is_some_and(|host| host.backend.is_some()))
    }
}
