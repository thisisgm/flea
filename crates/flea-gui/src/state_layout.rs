use super::Shell;
use crate::window::{
    composition::{Geometry, FALLBACK_BAR_HEIGHTS},
    lifecycle::Phase,
    startup::View,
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

    /// Auto-hide is on: the rail overlays the panes, so the toolbar offers to dock it.
    pub(crate) fn rail_auto_hide(&self) -> bool {
        let places = self
            .launch
            .settings
            .data
            .get("places")
            .unwrap_or(&flea::jsondoc::Json::Null);
        crate::rail::Mode::from_places(places) == crate::rail::Mode::Overlay
    }

    pub(crate) fn rail_mode(&self) -> crate::rail::Mode {
        let places = self
            .launch
            .settings
            .data
            .get("places")
            .unwrap_or(&flea::jsondoc::Json::Null);
        match crate::rail::Mode::from_places(places) {
            crate::rail::Mode::Overlay if self.rail_pinned => crate::rail::Mode::Docked,
            mode => mode,
        }
    }

    pub(crate) fn geometry_for(&self, view: View, window: &Window) -> Geometry {
        let viewport = self.seam.viewport().unwrap_or(window.viewport_size());
        let bars = self.font_key.as_ref().map_or(FALLBACK_BAR_HEIGHTS, |_| {
            let metrics = crate::list::Metrics::for_typeface(&self.active_typeface());
            (metrics.chrome, metrics.header)
        });
        let mut geometry = Geometry::with_bars_min_mode(
            (f32::from(viewport.width), f32::from(viewport.height)),
            &self.launch.settings,
            view,
            self.has_tabs(),
            bars,
            self.dual_min(),
            self.rail_mode(),
        );
        let detail = self.surfaces[0].detail_height;
        geometry.status.y = (geometry.status.y - detail).max(0.);
        geometry.status.height += detail;
        geometry.rail.height = (geometry.rail.height - detail).max(0.);
        for pane in &mut geometry.panes {
            pane.height = (pane.height - detail).max(0.);
        }
        if view != View::Dual && (self.slots.covers[0].is_some() || self.flash_covers(0)) {
            geometry.cover_single();
        }
        geometry
    }

    pub fn focus_pane(&mut self, side: usize, cx: &mut Context<Self>) {
        if side < 2 && (side == 0 || self.view == View::Dual) && self.panes[side].is_some() {
            self.focus_side = side;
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
            self.stop_tabs();
            self.strip.catchers.close(cx);
            for host in self.panes.iter_mut().flatten() {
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
