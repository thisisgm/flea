//! Settings > View "Window bar": the geometry its two choices beside "As shipped" lay out.
use super::composition::{rail, Geometry, Rect, Slots};
use super::startup::Settings;
use gpui::{prelude::*, Div, FocusHandle, Stateful};

/// The saved choice: "mixed" (As shipped), "list" (Over the list) or "window" (Across the window).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowBar {
    #[default]
    Mixed,
    List,
    Window,
}

impl WindowBar {
    pub(crate) fn of(settings: &Settings) -> Self {
        match flea::ui_logic_settings_pages::pages::word(&settings.data, &["windowBar"], "mixed") {
            "list" => Self::List,
            "window" => Self::Window,
            _ => Self::Mixed,
        }
    }

    /// Other than As shipped, Trash wears every folder's look: the bar's ground and the list's icon slot.
    pub(crate) fn unified(self) -> bool {
        self != Self::Mixed
    }
}

/// The docked places, drawn before the panes, and what draws after them: under a cover drawn from the window's left
/// edge, the places and the band above them go over that cover instead.
pub(super) fn docked_places(
    geometry: &Geometry,
    slots: &Slots,
    focus: &FocusHandle,
    glass: &super::glass::Grounds,
    editor: &mut Option<Stateful<Div>>,
) -> (Option<Div>, Vec<Div>) {
    let docked = slots
        .rail
        .as_ref()
        .filter(|_| !geometry.rail_overlay)
        .map(|view| rail::place(geometry, focus, slots.child(view.clone()), editor.take()));
    if geometry.cover_inset <= 0. {
        return (docked, Vec::new());
    }
    let band = geometry.cover_rail_band().map(|band| {
        band.element()
            .debug_selector(|| "cover-rail-band".into())
            .child(glass.chrome())
    });
    (None, band.into_iter().chain(docked).collect())
}

impl Geometry {
    /// A cover under "Window bar" Across the window: it takes the pane's whole height for its own strip, while the
    /// places keep their place below the band the bar would fill, so they never jump when the cover comes and goes.
    /// Its strip then spans the window from the left edge, as the bar does, and its rows keep the places' width as
    /// their inset; the places draw over the cover below that strip. At small text sizes the strip's buttons keep it
    /// taller than the bar, and the places then start under it.
    pub fn cover_below_bar(&mut self, strip: f32) {
        self.chrome.height = 0.;
        self.tabs.height = 0.;
        let inset = if self.rail_overlay {
            0.
        } else {
            self.panes[0].x
        };
        self.panes[0].x -= inset;
        self.panes[0].width += inset;
        self.cover_inset = inset;
        self.cover_strip = strip;
        if inset > 0. {
            let drop = (strip - self.rail.y).max(0.);
            self.rail.y += drop;
            self.rail.height = (self.rail.height - drop).max(0.);
        }
        self.panes[0].y = 0.;
        self.panes[0].height = self.status.y;
    }

    /// Fill the band left by hidden tabs, above the docked rail and below the cover's own strip, a bar tall.
    pub(super) fn cover_rail_band(&self) -> Option<Rect> {
        let strip = self.cover_strip;
        let height = self.rail.y - strip;
        (self.cover_inset > 0. && self.rail.width > 0. && height > 0.).then_some(Rect {
            x: self.rail.x,
            y: strip,
            width: self.rail.width,
            height,
        })
    }

    /// "Window bar" Over the list: the bar and the tabs start where the docked places end, and the places reach the
    /// top, as a cover such as Trash draws them. Hidden or overlaid places leave the bar across the window.
    pub fn bar_over_list(&mut self) {
        if self.rail_overlay || self.rail.width <= 0. {
            return;
        }
        let left = self.rail.x + self.rail.width;
        for bar in [&mut self.chrome, &mut self.tabs] {
            bar.width = (bar.x + bar.width - left).max(0.);
            bar.x = left;
        }
        self.rail.height += self.rail.y;
        self.rail.y = 0.;
    }
}

#[cfg(test)]
mod tests {
    use super::super::composition::Geometry;
    use super::super::startup::{Settings, View};

    fn base_geometry(tabs: bool) -> Geometry {
        let settings = Settings::from_json(flea::uischema::defaults());
        Geometry::measure(1200., 800., &settings, View::List, tabs)
    }

    #[test]
    fn bar_over_list_shifts_chrome_and_tabs_past_docked_rail() {
        let before = base_geometry(true);
        assert!(!before.rail_overlay && before.rail.width > 0.);
        let mut after = before.clone();
        after.bar_over_list();
        let left = before.rail.x + before.rail.width;
        assert_eq!(after.chrome.x, left);
        assert_eq!(after.chrome.width, before.chrome.width - left);
        assert_eq!(after.tabs.x, left);
        assert_eq!(after.tabs.width, before.tabs.width - left);
        assert_eq!(after.rail.y, 0.);
        assert_eq!(after.rail.height, before.rail.height + before.rail.y);
    }

    #[test]
    fn bar_over_list_leaves_overlay_or_hidden_rail_untouched() {
        let mut overlay = base_geometry(true);
        overlay.rail_overlay = true;
        let expected = overlay.clone();
        overlay.bar_over_list();
        assert_eq!(overlay.chrome, expected.chrome);
        assert_eq!(overlay.tabs, expected.tabs);
        assert_eq!(overlay.rail, expected.rail);

        let mut hidden = base_geometry(true);
        hidden.rail.width = 0.;
        let expected = hidden.clone();
        hidden.bar_over_list();
        assert_eq!(hidden.chrome, expected.chrome);
        assert_eq!(hidden.tabs, expected.tabs);
        assert_eq!(hidden.rail, expected.rail);
    }

    #[test]
    fn cover_below_bar_spans_full_width_and_keeps_rail_steady() {
        let before = base_geometry(true);
        assert!(!before.rail_overlay && before.panes[0].x > 0.);
        let mut after = before.clone();
        after.cover_below_bar(30.);
        assert_eq!(after.chrome.height, 0.);
        assert_eq!(after.tabs.height, 0.);
        assert_eq!(after.rail.y, before.rail.y);
        assert_eq!(after.rail.height, before.rail.height);
        assert_eq!(after.cover_inset, before.panes[0].x);
        assert_eq!(after.panes[0].x, 0.);
        assert_eq!(
            after.panes[0].width,
            before.panes[0].width + before.panes[0].x
        );
        assert_eq!(after.panes[0].y, 0.);
        assert_eq!(after.panes[0].height, before.status.y);
    }

    #[test]
    fn window_wide_cover_fills_the_band_above_docked_places_when_tabs_hide() {
        let mut geometry = base_geometry(true);
        let strip = 30.;
        assert!(geometry.cover_rail_band().is_none());
        let rail = geometry.rail;
        geometry.cover_below_bar(30.);
        let band = geometry.cover_rail_band().unwrap();
        assert_eq!(geometry.rail, rail);
        assert_eq!((band.x, band.width), (rail.x, rail.width));
        assert_eq!(band.y, strip);
        assert_eq!(band.y + band.height, rail.y);

        let mut without_tabs = base_geometry(false);
        without_tabs.cover_below_bar(30.);
        assert!(without_tabs.cover_rail_band().is_none());
    }

    #[test]
    fn a_strip_taller_than_the_bar_moves_the_places_under_it() {
        let before = base_geometry(false);
        let mut after = before.clone();
        after.cover_below_bar(before.rail.y + 6.);
        assert_eq!(after.rail.y, before.rail.y + 6.);
        assert_eq!(after.rail.height, before.rail.height - 6.);
        assert!(after.cover_rail_band().is_none());

        let mut tabs = base_geometry(true);
        let rail = tabs.rail;
        tabs.cover_below_bar(36.);
        assert_eq!(tabs.rail, rail);
        assert_eq!(tabs.cover_rail_band().unwrap().y, 36.);
    }

    #[test]
    fn cover_below_bar_uses_zero_inset_when_rail_is_overlay() {
        let mut geom = base_geometry(false);
        geom.rail_overlay = true;
        let pane_x = geom.panes[0].x;
        let pane_w = geom.panes[0].width;
        geom.cover_below_bar(30.);
        assert_eq!(geom.cover_inset, 0.);
        assert_eq!(geom.panes[0].x, pane_x);
        assert_eq!(geom.panes[0].width, pane_w);
    }
}
