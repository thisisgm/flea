//! The pane's scroll under the wheel, over a section's rows or a standing search's results.
use super::{geometry, Kind, Panel, Row};

impl Panel {
    /// Each row's height: shaped hint and colliding label lines once drawn, a monospace estimate before.
    pub fn heights(&self) -> Vec<f32> {
        let mut out = if self.lines.len() == self.rows.len() {
            geometry::heights(&self.rows, &self.lines, self.scale)
        } else {
            let lines: Vec<usize> = self
                .rows
                .iter()
                .map(|row| match row.kind {
                    Kind::Hint if !row.elide_right => {
                        let s = self.scale;
                        let inset = if row.footer {
                            2. * s.of(geometry::PAD_X)
                        } else {
                            s.label_x() + s.of(geometry::PAD_X)
                        };
                        geometry::estimated_lines(
                            &row.label.resolve(&self.catalog),
                            s.line(12.),
                            self.pane.0 - inset,
                        )
                    }
                    _ => 1,
                })
                .collect();
            geometry::heights(&self.rows, &lines, self.scale)
        };
        self.adjust_tag_heights(&mut out);
        out
    }

    pub(crate) fn fade_height(
        rows: &[Row],
        heights: &[f32],
        scroll: f32,
        viewport: f32,
        scale: geometry::Scale,
    ) -> f32 {
        if !geometry::fade_shown(heights, scroll, viewport) {
            return 0.;
        }
        let mut visible = scroll + viewport;
        for (row, &height) in rows.iter().zip(heights) {
            if visible < height {
                // The row can lose its bottom padding while its checkbox still fits.
                let bottom = match row.kind {
                    Kind::Check => (height + scale.even(geometry::CHECK)) / 2.,
                    Kind::Group if row.master => height - scale.line(geometry::GROUP_BOTTOM),
                    _ => height,
                };
                if visible >= bottom {
                    visible -= bottom.ceil();
                }
                return visible.floor().clamp(0., scale.of(geometry::FADE));
            }
            visible -= height;
        }
        0.
    }

    /// A wheel turn's travel down the list the pane shows, kept inside the content.
    pub fn wheel(&mut self, travel: f32) {
        if !travel.is_finite() || travel == 0. {
            return;
        }
        if self.query.as_deref().is_some_and(|query| !query.is_empty()) {
            let most = (self.results_height - self.pane.1).max(0.);
            self.results_scroll = (self.results_scroll + travel).clamp(0., most);
            return;
        }
        let most = (self.heights().iter().sum::<f32>() - self.pane.1).max(0.);
        let next = (self.scroll + travel).clamp(0., most);
        if next != self.scroll {
            self.pending_reveal = false;
            self.scroll = next;
        }
    }

    /// Brings a partially clipped row or search result fully into view without activating it.
    pub(in crate::g2::settings_pages) fn reveal_shown(&mut self, index: usize, hit: Option<usize>) {
        if let Some(hit) = hit {
            self.hit = hit;
            self.hit_moved = true;
            return;
        }
        let Some(row_id) = self.rows.get(index).map(|row| row.id.clone()) else {
            return;
        };
        self.commit_other_tag_edit(index);
        if let Some(next_index) = self.rows.iter().position(|row| {
            row.id == row_id
                && row.kind == Kind::HiddenDevice
                && flea::ui_logic_settings_pages::rows::focusable(row)
        }) {
            self.focus_pane_row(next_index);
            self.reveal();
        }
    }

    /// The drawn results' heights and the lines the highlighted one shows on; returns the scroll they are drawn at.
    pub fn results_laid_out(&mut self, heights: &[f32], hit: Option<(usize, usize)>) -> f32 {
        self.results_height = heights.iter().sum();
        let viewport = self.pane.1;
        if std::mem::take(&mut self.hit_moved)
            && let Some((from, at)) = hit.filter(|(from, at)| from <= at && *at < heights.len())
        {
            let top: f32 = heights[..from].iter().sum();
            let bottom = heights[..=at].iter().sum::<f32>() + geometry::FADE;
            if top < self.results_scroll {
                self.results_scroll = top;
            } else if bottom > self.results_scroll + viewport {
                self.results_scroll = bottom - viewport;
            }
        }
        self.results_scroll = self
            .results_scroll
            .clamp(0., (self.results_height - viewport).max(0.));
        self.results_scroll
    }
}
