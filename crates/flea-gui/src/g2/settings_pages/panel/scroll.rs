//! The pane's scroll under the wheel, over a section's rows or a standing search's results.
use super::{geometry, Kind, Panel, Row};

/// Last measured search-results viewport and row heights so reflow can keep a visible hit on screen.
#[derive(Default)]
pub(super) struct ResultsLayout {
    viewport: f32,
    heights: Vec<f32>,
    hit_visible: bool,
}

#[derive(Clone, Copy)]
struct HitBands {
    reveal_top: f32,
    reveal_bottom: f32,
    row_top: f32,
    row_bottom: f32,
}

fn hit_bands(
    heights: &[f32],
    hit: Option<(usize, usize)>,
    viewport: f32,
    scale: geometry::Scale,
) -> Option<HitBands> {
    let (from, at) = hit.filter(|(from, at)| from <= at && *at < heights.len())?;
    let heading_top: f32 = heights[..from].iter().sum();
    let row_top: f32 = heights[..at].iter().sum();
    let row_h = heights[at].max(0.);
    let row_bottom = row_top + row_h;
    let fade = if at + 1 < heights.len() {
        scale.of(geometry::FADE)
    } else {
        0.
    };
    let (reveal_top, reveal_bottom) = if from < at && row_bottom - heading_top <= viewport {
        (heading_top, (row_bottom + fade).min(heading_top + viewport))
    } else {
        let room = (viewport - row_h).max(0.);
        (row_top, row_bottom + fade.min(room))
    };
    Some(HitBands {
        reveal_top,
        reveal_bottom,
        row_top,
        row_bottom,
    })
}

impl Panel {
    pub(in crate::g2::settings_pages) fn laid_out_with_groups(
        &mut self,
        pane: (f32, f32),
        lines: Vec<usize>,
        group_layouts: Vec<geometry::GroupLayoutKind>,
    ) {
        if pane != self.pane || lines != self.lines || group_layouts != self.group_layouts {
            self.pane = pane;
            self.lines = lines;
            self.group_layouts = group_layouts;
            self.reveal();
        }
    }

    /// Each row's height: shaped hint and colliding label lines once drawn, a monospace estimate before.
    pub fn heights(&self) -> Vec<f32> {
        let mut out = if self.lines.len() == self.rows.len() {
            geometry::heights_with_groups(&self.rows, &self.lines, &self.group_layouts, self.scale)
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

    pub(super) fn reset_results_layout(&mut self) {
        self.results_scroll = 0.;
        self.results_layout = ResultsLayout::default();
    }

    /// The drawn results' heights and the lines the highlighted one shows on; returns the scroll they are drawn at.
    pub fn results_laid_out(&mut self, heights: &[f32], hit: Option<(usize, usize)>) -> f32 {
        self.results_height = heights.iter().sum();
        let viewport = self.pane.1;
        let max_scroll = (self.results_height - viewport).max(0.);
        let first_layout =
            self.results_layout.heights.is_empty() || self.results_layout.viewport <= 0.;
        let geometry_changed = !first_layout
            && ((viewport - self.results_layout.viewport).abs() > 0.5
                || self.results_layout.heights.len() != heights.len()
                || self
                    .results_layout
                    .heights
                    .iter()
                    .zip(heights)
                    .any(|(a, b)| (a - b).abs() > 0.5));
        let should_reveal = std::mem::take(&mut self.hit_moved)
            || first_layout
            || (geometry_changed && self.results_layout.hit_visible);
        let bands = (viewport > 0.)
            .then(|| hit_bands(heights, hit, viewport, self.scale))
            .flatten();
        if should_reveal && let Some(bands) = bands {
            if bands.reveal_top < self.results_scroll {
                self.results_scroll = bands.reveal_top;
            } else if bands.reveal_bottom > self.results_scroll + viewport {
                self.results_scroll = (bands.reveal_bottom - viewport).min(bands.reveal_top);
            }
        }
        self.results_scroll = self.results_scroll.clamp(0., max_scroll);
        self.results_layout.viewport = viewport;
        self.results_layout.heights.clear();
        self.results_layout.heights.extend_from_slice(heights);
        self.results_layout.hit_visible = bands.is_some_and(|bands| {
            let visible_top = bands.row_top.max(self.results_scroll);
            let visible_bottom = bands.row_bottom.min(self.results_scroll + viewport);
            (visible_bottom - visible_top) >= (bands.row_bottom - bands.row_top).min(viewport) - 0.5
        });
        self.results_scroll
    }
}
