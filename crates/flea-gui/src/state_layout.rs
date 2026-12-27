use super::Shell;
use crate::window::{
    composition::Geometry, composition_bar::WindowBar, lifecycle::Phase, startup::View,
};
use gpui::{Context, Window};

impl Shell {
    pub(crate) fn has_tabs(&self) -> bool {
        // TabBar.qml open is tabCount > 1 in every view; in Dual the strip spans both panes for the focused one.
        self.tab_strip_visible()
    }

    pub(crate) fn geometry(&self, window: &Window) -> Geometry {
        self.geometry_for(self.view, window)
    }

    pub(crate) fn rail_window_width(&self, window: &Window) -> f32 {
        self.seam
            .viewport()
            .unwrap_or(window.viewport_size())
            .width
            .into()
    }

    pub(crate) fn geometry_for(&self, view: View, window: &Window) -> Geometry {
        let viewport = self.seam.viewport().unwrap_or(window.viewport_size());
        let bar = self
            .font_key
            .as_ref()
            .map_or(crate::list::Metrics::BAR_HEIGHT, |_| {
                crate::list::Metrics::for_typeface(&self.active_typeface()).chrome
            });
        let mut geometry = Geometry::with_bars_min(
            f32::from(viewport.width),
            f32::from(viewport.height),
            &self.launch.settings,
            view,
            self.has_tabs(),
            bar,
            self.dual_min(),
        );
        let detail = self.surfaces[0].detail_height;
        geometry.status.y = (geometry.status.y - detail).max(0.);
        geometry.status.height += detail;
        geometry.rail.height = (geometry.rail.height - detail).max(0.);
        for pane in &mut geometry.panes {
            pane.height = (pane.height - detail).max(0.);
        }
        let bar = crate::window::composition_bar::WindowBar::of(&self.launch.settings);
        if view != View::Dual && (self.slots.covers[0].is_some() || self.flash_covers(0)) {
            // Only Trash reads the inset that keeps its body beside the places; the flasher takes its whole rectangle.
            if bar == WindowBar::Window && !self.flash_covers(0) {
                let face = self.font_key.as_ref().map(|_| self.active_typeface());
                let board = face.map_or_else(Default::default, |face| {
                    crate::g2::trash_browser::board::Board::at(&face)
                });
                geometry.cover_below_bar(board.strip_h);
            } else {
                geometry.cover_single();
            }
        } else {
            if bar == WindowBar::List {
                geometry.bar_over_list();
            }
            if self.seam.viewport().is_none() {
                let drag = self.list_preview.drag.filter(|_| view == self.view);
                geometry.split_list(view, &self.launch.settings.data, drag);
            }
        }
        geometry
    }

    pub(crate) fn set_focus_side(&mut self, side: usize) {
        if self.focus_side != side {
            self.cancel_pending_input();
            if self.view == View::Dual {
                self.user_keys.goto.cancel();
            }
        }
        self.focus_side = side;
    }

    pub fn focus_pane(&mut self, side: usize, cx: &mut Context<Self>) {
        if side < 2 && (side == 0 || self.view == View::Dual) && self.panes[side].is_some() {
            self.set_focus_side(side);
            self.focus_rail(false, cx);
            self.keyboard.context = flea::keys::Context::Listing;
            if self.view == View::Dual {
                self.dual_focus.last_side = side;
            }
            self.remember_dual();
            cx.notify();
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.lifecycle.begin_close() {
            self.network_shutdown(cx);
            self.presentation.close();
            self.sync_search_coverage();
            self.stop_selection_previews(window, cx);
            self.deadlines = [None, None];
            self.dual_focus.retire.cancel();
            self.stop_tabs();
            self.finish_state_writes();
            self.strip.catchers.close(cx);
            for host in self.panes.iter_mut().flatten() {
                host.list.borrow().pictures.flush_retired(window, cx);
                host.transition = None;
                host.pane.swap.mark_shown(false, host.pane.now());
                if let Some(backend) = &host.backend {
                    backend.quit();
                }
            }
            cx.notify();
        }
        let closed = self.lifecycle.phase() == Phase::Closed;
        if closed {
            window.remove_window();
        }
        closed
    }
}
