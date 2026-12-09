//! Settings > View "Window bar": the geometry its two choices beside "As shipped" lay out.
use super::composition::Geometry;

impl Geometry {
    /// A cover under "Window bar" Across the window: it takes the pane's whole height for its own strip, while the
    /// places keep their place below the band the bar would fill, so they never jump when the cover comes and goes.
    /// Its strip then spans the window from the left edge, as the bar does, and its rows keep the places' width as
    /// their inset; the places draw over the cover below that strip.
    pub fn cover_below_bar(&mut self) {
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
        self.panes[0].y = 0.;
        self.panes[0].height = self.status.y;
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
        after.cover_below_bar();
        assert_eq!(after.chrome.height, 0.);
        assert_eq!(after.tabs.height, 0.);
        assert_eq!(after.rail.y, before.rail.y);
        assert_eq!(after.rail.height, before.rail.height);
        assert_eq!(after.cover_inset, before.panes[0].x);
        assert_eq!(after.panes[0].x, 0.);
        assert_eq!(after.panes[0].width, before.panes[0].width + before.panes[0].x);
        assert_eq!(after.panes[0].y, 0.);
        assert_eq!(after.panes[0].height, before.status.y);
    }

    #[test]
    fn cover_below_bar_uses_zero_inset_when_rail_is_overlay() {
        let mut geom = base_geometry(false);
        geom.rail_overlay = true;
        let pane_x = geom.panes[0].x;
        let pane_w = geom.panes[0].width;
        geom.cover_below_bar();
        assert_eq!(geom.cover_inset, 0.);
        assert_eq!(geom.panes[0].x, pane_x);
        assert_eq!(geom.panes[0].width, pane_w);
    }
}
