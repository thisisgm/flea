//! Apply pending listing preferences once the pane can accept them.
use crate::state::Shell;
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn settle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..2 {
            if !self.settings.relist[side] {
                continue;
            }
            let Some(host) = &mut self.panes[side] else {
                self.settings.relist[side] = false;
                self.settings.relist_fresh[side] = false;
                continue;
            };
            if host.stopped {
                self.settings.relist[side] = false;
                self.settings.relist_fresh[side] = false;
                continue;
            }
            if host.nav.busy(&host.pane) {
                continue;
            }
            let asked = if self.settings.relist_fresh[side] && host.grid_anchor_viewport().is_none()
            {
                host.nav.fresh_preferences(&mut host.pane)
            } else {
                host.reread_preferences()
            };
            if asked {
                self.settings.relist[side] = false;
                self.settings.relist_fresh[side] = false;
                self.run_navigation(side, window, cx);
            }
        }
    }

    /// Folder size changed: every pane drops the other mode's answers, and a pane sorted by size lists again.
    pub(super) fn switch_folder_size(&mut self, mode: flea::ui_logic_settings_pages::FolderSize) {
        for (side, host) in self.panes.iter_mut().enumerate() {
            let Some(host) = host else { continue };
            let mut list = host.list.borrow_mut();
            if let Some(backend) = &host.backend {
                host.sizes.switch_mode(mode, backend, &mut list);
            } else {
                host.sizes.reset_mode(mode, &mut list);
            }
            if host.nav.order.key == "size" {
                self.settings.relist[side] = true;
            }
        }
    }
}
