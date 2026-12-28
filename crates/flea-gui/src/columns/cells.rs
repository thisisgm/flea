//! Where one Columns row's cells sit inside its track.
use super::geometry::CHEVRON;
use crate::list::Metrics;

/// Room for eight characters of a name, in row paddings: a character is 0.6 of the text size, which a padding matches.
const NAME_ROOM: f32 = 5.;

/// One row's cells inside a track, ColumnRow.qml's anchors over the board's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cells {
    pub mark_x: f32,
    pub name_x: f32,
    pub name_right: f32,
    pub size_right: Option<f32>,
    pub chevron_x: Option<f32>,
}

pub fn cells_in(
    width: f32,
    metrics: &Metrics,
    shows_size: bool,
    chevron: bool,
    size_w: f32,
) -> Cells {
    let Metrics { pad, lane, .. } = *metrics;
    let content = (width - lane).max(0.);
    let chevron_w = if chevron { CHEVRON } else { 0. };
    let air = air(content, metrics, shows_size, size_w);
    let (pad, gap) = (pad * air, metrics.gap * air);
    let size_right = content - pad - chevron_w - if shows_size { gap } else { 0. };
    Cells {
        mark_x: metrics.pad,
        name_x: metrics.label_x(),
        name_right: size_right - if shows_size { size_w + gap } else { 0. },
        size_right: shows_size.then_some(size_right),
        chevron_x: chevron.then_some(content - pad - CHEVRON),
    }
}

/// The share of the right padding and gaps a track keeps: at large text a narrow one gives them up before the name's last cells.
fn air(content: f32, metrics: &Metrics, shows_size: bool, size_w: f32) -> f32 {
    let left = content - CHEVRON - metrics.label_x() - NAME_ROOM * metrics.pad;
    if shows_size {
        ((left - size_w) / (metrics.pad + 2. * metrics.gap)).clamp(0.2, 1.)
    } else {
        // Without a size the scrollbar's lane is margin enough beside the name.
        (left / metrics.pad).clamp(0., 1.)
    }
}

impl Cells {
    /// The clipboard slot's left edge, clear of the name and the metadata.
    pub fn clip_x(&self) -> f32 {
        self.name_right
            - super::paint::CLIP
            - if self.chevron_x.is_none() {
                CHEVRON
            } else {
                0.
            }
    }
}

pub fn name_budget_in(
    width: f32,
    metrics: &Metrics,
    shows_size: bool,
    chevron: bool,
    size_w: f32,
    advance: f32,
) -> usize {
    if advance <= 0. {
        return 0;
    }
    let c = cells_in(width, metrics, shows_size, chevron, size_w);
    ((c.name_right - c.name_x) / advance).floor().max(0.) as usize
}
