//! Disclosure animation shares the list's glide clock and easing. The producer
//! commits immediately; only paint retains the outgoing section until it closes.
use super::layout::Spacing;
use super::*;
use crate::input::scroll::{return_at, RETURN_MS};
use flea::ui_logic_rail_places::order::{Heading, RailSection};
use foldhash::HashMap;
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Folds {
    /// In section order, one for each section still in motion.
    live: Vec<Fold>,
    /// The heading spacing the last frame drew.
    pub(super) shown: Option<Spacing>,
    glide: Option<Glide>,
    /// The rail stays where the fold was pressed until its last frame, so no refresh scrolls it.
    pub(crate) anchored: bool,
}

/// Large text fits its heading spacing to the rows, so a fold moves that spacing on the same clock.
pub(super) struct Glide {
    from: Spacing,
    start: Instant,
    progress: f32,
}

impl Glide {
    fn ease(&self, from: f32, to: f32) -> f32 {
        from + (to - from) * self.progress
    }

    pub fn spacing(&self, to: Spacing) -> Spacing {
        Spacing {
            top: self.ease(self.from.top, to.top),
            panel_gap: self.ease(self.from.panel_gap, to.panel_gap),
            heading: to
                .heading
                .map(|to| self.ease(self.from.heading.unwrap_or(to), to)),
            lead: None,
        }
    }

    pub fn gap(&self, section: usize, to: f32) -> f32 {
        self.ease(self.from.gap(section), to)
    }
}

fn elapsed(start: Instant, now: Instant) -> f64 {
    now.saturating_duration_since(start).as_secs_f64() * 1000.
}

pub(super) struct Fold {
    heading: Heading,
    index: usize,
    start: Instant,
    from: f32,
    pub open: f32,
    outgoing: Option<(Rc<Vec<DrawnSection>>, usize)>,
}

impl Fold {
    fn sample(&self, now: Instant) -> f32 {
        let target = if self.outgoing.is_some() { 0. } else { 1. };
        return_at(
            self.from.into(),
            target,
            elapsed(self.start, now),
            RETURN_MS,
        ) as f32
    }

    pub fn outgoing(&self) -> Option<&DrawnSection> {
        self.outgoing.as_ref().map(|(sections, i)| &sections[*i])
    }
}

impl Folds {
    pub(super) fn at(&self, index: usize) -> Option<&Fold> {
        let at = self.live.binary_search_by_key(&index, |fold| fold.index);
        at.ok().map(|at| &self.live[at])
    }

    pub(super) fn glide(&self) -> Option<&Glide> {
        self.glide.as_ref()
    }

    pub(crate) fn remap(&mut self, old: &[RailSection], new: &[RailSection]) {
        if old
            .iter()
            .map(|s| &s.heading)
            .eq(new.iter().map(|s| &s.heading))
        {
            return;
        }
        if let Some(glide) = &mut self.glide {
            glide.from.lead = None;
        }
        if self.live.is_empty() {
            return;
        }
        let at: HashMap<&Heading, usize> = new
            .iter()
            .enumerate()
            .map(|(index, section)| (&section.heading, index))
            .collect();
        self.live.retain_mut(|fold| {
            let index = at.get(&fold.heading);
            fold.index = index.copied().unwrap_or_default();
            index.is_some()
        });
        self.live.sort_unstable_by_key(|fold| fold.index);
    }

    pub(super) fn advance(&mut self, now: Instant, reduced: bool) -> bool {
        let moving = |start| !reduced && elapsed(start, now) < RETURN_MS;
        self.live.retain_mut(|fold| {
            fold.open = fold.sample(now);
            moving(fold.start)
        });
        self.glide.take_if(|glide| !moving(glide.start));
        if let Some(glide) = &mut self.glide {
            glide.progress = return_at(0., 1., elapsed(glide.start, now), RETURN_MS) as f32;
        }
        !self.live.is_empty() || self.glide.is_some()
    }
}

impl RowsModel {
    pub(crate) fn animate_fold(&mut self, heading: &Heading, index: usize, cx: &App) {
        let now = cx.background_executor().now();
        let closing = !self.sections[index].rows.is_empty();
        let from = self
            .folds
            .at(index)
            .map_or(if closing { 1. } else { 0. }, |f| f.sample(now));
        self.folds.live.retain(|f| f.index != index);
        if cx.reduce_motion() {
            return;
        }
        // Only large text has spacing to move; the rest of the rail keeps the board's.
        let shown = self.folds.shown.filter(|from| from.heading.is_some());
        self.folds.glide = shown.map(|from| Glide {
            from,
            start: now,
            progress: 0.,
        });
        if from == if closing { 0. } else { 1. } {
            return;
        }
        let at = self.folds.live.partition_point(|f| f.index < index);
        let fold = Fold {
            heading: heading.clone(),
            index,
            start: now,
            from,
            open: from,
            outgoing: closing.then(|| (self.sections.clone(), index)),
        };
        self.folds.live.insert(at, fold);
    }
}

pub(super) fn chevron_rotation(
    slot: Bounds<Pixels>,
    open: f32,
    window: &Window,
) -> TransformationMatrix {
    let direction = if window.layout_mirrored() { -1. } else { 1. };
    let center = slot.center();
    let scale = window.scale_factor();
    TransformationMatrix::unit()
        .translate(center.scale(scale))
        .rotate(gpui::radians(
            direction * open * std::f32::consts::FRAC_PI_2,
        ))
        .translate(center.scale(-scale))
}

impl LaidHeader {
    /// The disclosure mark, one gap after the heading.
    pub(super) fn chevron(&self, metrics: &RailMetrics) -> Rect {
        Rect::new(
            self.rect.x + self.rect.width + metrics.gap,
            self.rect.y + self.top_padding + (self.text_height - metrics.slot) / 2.,
            metrics.slot,
            metrics.slot,
        )
    }

    /// The cursor and hover plate: as wide as the rail, with the text at its middle.
    pub(super) fn plate(&self, width: f32) -> Rect {
        let lead = self.rect.y + self.top_padding - self.hit.y;
        Rect::new(self.hit.x, self.hit.y, width, 2. * lead + self.text_height)
    }

    /// Where the heading may paint: up to the disclosure mark and never under it.
    pub(super) fn text_slot(&self, metrics: &RailMetrics) -> Rect {
        let end = self.chevron(metrics).x;
        Rect::new(self.hit.x, self.rect.y, end - self.hit.x, self.rect.height)
    }
}
