use super::Shell;
use crate::window::{composition::Geometry, startup::View};
use gpui::Window;

const FALLBACK_HEADER_HEIGHT: f32 = 27.;

impl Shell {
    pub(crate) fn has_tabs(&self) -> bool {
        // TabBar.qml open is tabCount > 1 in every view; in Dual the strip spans both panes for the focused one.
        self.tab_strip_visible()
    }

    pub(crate) fn geometry(&self, window: &Window) -> Geometry {
        self.geometry_for(self.view, window)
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
        let mut geometry = Geometry::with_header_min_mode(
            (f32::from(viewport.width), f32::from(viewport.height)),
            &self.launch.settings,
            view,
            self.has_tabs(),
            self.font_key.as_ref().map_or(FALLBACK_HEADER_HEIGHT, |_| {
                crate::list::Metrics::for_typeface(&self.active_typeface()).header
            }),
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
}
