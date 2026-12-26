//! The command palette's own capture of the listing menu: never drawn, held while the palette is open.
use super::join::identity;
use crate::state::Shell;
use flea::ui_logic_settings_pages::sheet::Decision;
use gpui::{App, Context, Window};

impl Shell {
    fn palette_open(&self, cx: &App) -> bool {
        self.settings
            .sheet
            .as_ref()
            .is_some_and(|view| view.read(cx).sheet.is_palette())
    }

    fn trash_covers(&self, side: usize, cx: &App) -> bool {
        self.trash_opened(cx) && self.trash.as_ref().is_some_and(|host| host.side == side)
    }

    /// True while an open palette holds the undrawn menu capture its rows come from.
    pub(crate) fn palette_menu_held(&self, cx: &App) -> bool {
        self.menu.from_sheet && self.menu.captured.is_some() && self.palette_open(cx)
    }

    /// Whether the undrawn capture still names the focused pane's listing, cursor and marks.
    pub(crate) fn palette_captured(&self) -> bool {
        self.menu.from_sheet
            && self.menu.captured.as_ref().is_some_and(|capture| {
                capture.side == self.focus_side && capture.identity == self.menu_identity()
            })
    }

    /// Captures the menu key's target without drawing it, so the palette reads the menu's own facts and checks.
    pub(crate) fn begin_palette_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.focus_side;
        let Some(host) = &self.panes[side] else {
            return;
        };
        // Replacing the snapshot would cancel a review or launch that still owns it.
        if self.trash_covers(side, cx)
            || self.delete_review_out(side, cx)
            || self.menu_launching(side)
        {
            return;
        }
        let row = (host.pane.held.total > 0).then_some(host.pane.cursor);
        let (target, asked) = (self.palette_target(), self.menu.sequence);
        self.begin_listing_menu(side, row, None, (false, None, false, false), window, cx);
        if self.menu.sequence != asked {
            self.menu.palette_tried = target;
        }
    }

    pub(crate) fn menu_launching(&self, side: usize) -> bool {
        self.menu
            .launching
            .iter()
            .any(|&(launch_side, _)| launch_side == side)
    }

    fn delete_review_out(&self, side: usize, cx: &App) -> bool {
        self.operations.fileops.deleting[side].is_some()
            || self
                .overlay
                .as_ref()
                .is_some_and(|view| view.read(cx).model.menu_review_out())
    }

    /// The identity a capture taken now would carry.
    fn palette_target(&self) -> String {
        let side = self.focus_side;
        self.panes[side].as_ref().map_or_else(String::new, |host| {
            let background = host.pane.held.total == 0 || self.locked_folder(side).is_some();
            identity(host, side, background)
        })
    }

    /// Captures again once a listing that was loading when the palette opened, or moved under it, has landed.
    pub(crate) fn sync_palette_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.palette_open(cx) || self.palette_captured() || self.pane_card_showing(cx) {
            return;
        }
        let loaded = self.panes[self.focus_side]
            .as_ref()
            .is_some_and(|host| !host.stopped && !host.pane.busy());
        // A capture the backend refused is not asked for again until the listing, cursor or marks change.
        if loaded && self.menu.palette_tried != self.palette_target() {
            self.begin_palette_menu(window, cx);
        }
    }

    /// Lets the capture go as the palette closes, unless a menu choice still needs its checks.
    pub(crate) fn release_palette_menu(
        &mut self,
        decision: Option<&Decision>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu.palette_tried.clear();
        let chosen = matches!(
            decision,
            Some(Decision::Menu { .. } | Decision::Confirm { .. })
        );
        if self.palette_menu_held(cx) && !chosen {
            self.retire_menu(window, cx);
        }
    }
}
