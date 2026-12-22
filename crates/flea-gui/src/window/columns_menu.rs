//! Neighbour menus retain their drawn directory and row without navigating the pane.
use super::gestures::NeighbourTap;
use crate::{g2::context_menus::target::PathMenu, state::Shell, window::navigate::Step};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn columns_neighbour_menu(
        &mut self,
        side: usize,
        target: PathMenu,
        at: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin_menu_kept(
            side,
            target.row.as_ref().map(|_| 0),
            at,
            (false, Some(target), false, true),
            window,
            cx,
        );
    }
    /// Promote the row's folder with that row selected, then keep its path for the second tap.
    pub(super) fn columns_select_neighbour(
        &mut self,
        side: usize,
        tap: NeighbourTap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        host.nav.pending_select = Some(tap.path.clone());
        if self.user_step(side, Step::OpenPlace(tap.base.clone()), window, cx) != Ok(true) {
            if let Some(host) = self.panes[side].as_mut() {
                host.nav.pending_select = None;
            }
            return;
        }
        if let Some(columns) = self.panes[side]
            .as_mut()
            .and_then(|host| host.columns.as_mut())
        {
            columns.neighbour_tap = Some(tap);
        }
    }
}
