//! Large-text rail spacing. Row pitch stays fixed for paint, hit testing and cursor reveal.
use super::{DrawnSection, RailMetrics};
use flea::ui_logic_rail_places::rail::Group;

/// The heading spacing one frame draws.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in super::super) struct Spacing {
    pub top: f32,
    pub panel_gap: f32,
    pub heading: Option<f32>,
    /// The drive heading and its own gap, when that gap sends it below the fold.
    pub lead: Option<(usize, f32)>,
}

impl Spacing {
    pub fn of(metrics: &RailMetrics) -> Self {
        Self {
            top: metrics.top,
            panel_gap: metrics.panel_gap,
            heading: metrics.heading,
            lead: None,
        }
    }

    pub fn gap(&self, section: usize) -> f32 {
        self.lead
            .filter(|(at, _)| *at == section)
            .map_or(self.panel_gap, |(_, gap)| gap)
    }
}

fn devices(section: &DrawnSection) -> bool {
    section
        .rows
        .first()
        .is_some_and(|row| row.group == Group::Device)
}

pub(super) fn fit_headings(
    metrics: &mut RailMetrics,
    sections: &[DrawnSection],
    height: f32,
    extra_height: f32,
    first_device_extra: f32,
) {
    let Some(heading) = metrics.heading else {
        return;
    };
    let count = sections.iter().filter(|s| !s.heading.is_empty()).count();
    if count == 0 {
        return;
    }
    let rows = sections.iter().map(|s| s.rows.len()).sum::<usize>();
    let gaps = 2. * metrics.top + sections.len().saturating_sub(1) as f32 * metrics.panel_gap;
    let available = height - rows as f32 * metrics.row - extra_height;
    let minimum = (metrics.row * 2. / 3.)
        .ceil()
        .max(metrics.slot + metrics.gap);
    let target = ((available - gaps) / count as f32).floor();
    let pitch = heading.min(target.max(minimum));
    metrics.heading = Some(pitch);

    // Spend spare heading space first, then scale the outside and inter-group gaps together.
    let spare = available - count as f32 * pitch;
    if spare >= gaps {
        return;
    }
    let scale = if spare >= 0. {
        spare / gaps
    } else {
        // More drives or plugin sections may still need scrolling. Fit through the first drive.
        let Some(at) = sections.iter().position(devices) else {
            return;
        };
        let before = sections[..at].iter().map(|s| s.rows.len()).sum::<usize>();
        let headings = sections[..=at]
            .iter()
            .filter(|s| !s.heading.is_empty())
            .count();
        let room = height
            - (before + 1) as f32 * metrics.row
            - first_device_extra
            - headings as f32 * pitch;
        if room < 0. {
            return;
        }
        (room / (metrics.top + at as f32 * metrics.panel_gap)).min(1.)
    };
    metrics.top = (metrics.top * scale).floor();
    metrics.panel_gap = (metrics.panel_gap * scale).floor();
}

// Use the unscrolled origin so a drive heading can scroll with its first row.
pub(super) fn group_gap(
    spacing: &Spacing,
    section: &DrawnSection,
    remaining: f32,
    first_row: f32,
) -> f32 {
    if let Some(heading) = spacing.heading
        && devices(section)
        && remaining < spacing.panel_gap + heading + first_row
    {
        return spacing.panel_gap.max(remaining);
    }
    spacing.panel_gap
}
