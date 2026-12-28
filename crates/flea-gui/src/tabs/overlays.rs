//! Only an accepted tab change closes the pane's Quick Look, filter and search walk; a refused one keeps them.
use crate::state::Shell;
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn reset_tab_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in 0..2 {
            let notice = &mut self.strip.notice[side];
            let preview = std::mem::take(&mut notice.close_preview);
            let overlay = std::mem::take(&mut notice.drop_overlay);
            if preview
                && self
                    .quick_look
                    .as_ref()
                    .is_some_and(|host| host.side == side)
            {
                self.quick_look_tab_switch(window, cx);
            }
            if overlay {
                // A running write keeps its cover; an idle one closes with the folder it stood over.
                let flash = &mut self.operations.archive.flash;
                if flash.shown() && self.operations.archive.flash_side == side && !flash.running() {
                    let effects = flash.close();
                    self.archive_effects(side, effects, window, cx);
                }
                if let Some(host) = self.panes[side].as_mut()
                    && host.jump.owner.up()
                {
                    host.jump.close();
                }
                self.filter_update(
                    side,
                    |filter, pane| {
                        filter.close(pane);
                        None
                    },
                    cx,
                );
                self.search_leave(side, window, cx);
            }
        }
    }
}
