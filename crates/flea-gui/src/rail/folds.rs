//! Disclosure animation shares the list's glide clock and easing. The producer
//! commits immediately; only paint retains the outgoing section until it closes.
use super::*;
use crate::input::scroll::{return_at, RETURN_MS};
use flea::ui_logic_rail_places::order::{Heading, RailSection};
use std::time::Instant;

#[derive(Default)]
pub(crate) struct Folds(Vec<Fold>);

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
        let elapsed = now.saturating_duration_since(self.start).as_secs_f64() * 1000.;
        let target = if self.outgoing.is_some() { 0. } else { 1. };
        return_at(self.from.into(), target, elapsed, RETURN_MS) as f32
    }

    pub fn outgoing(&self) -> Option<&DrawnSection> {
        self.outgoing.as_ref().map(|(sections, i)| &sections[*i])
    }
}

impl Folds {
    pub(super) fn at(&self, index: usize) -> Option<&Fold> {
        self.0.iter().find(|fold| fold.index == index)
    }

    pub(crate) fn remap(&mut self, sections: &[RailSection]) {
        self.0.retain_mut(|fold| {
            let Some(index) = sections.iter().position(|s| s.heading == fold.heading) else {
                return false;
            };
            fold.index = index;
            true
        });
    }

    pub(super) fn advance(&mut self, now: Instant, reduced: bool) -> bool {
        self.0.retain_mut(|fold| {
            fold.open = fold.sample(now);
            !reduced && now.saturating_duration_since(fold.start).as_secs_f64() * 1000. < RETURN_MS
        });
        !self.0.is_empty()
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
        self.folds.0.retain(|f| f.index != index);
        if cx.reduce_motion() || from == if closing { 0. } else { 1. } {
            return;
        }
        self.folds.0.push(Fold {
            heading: heading.clone(),
            index,
            start: now,
            from,
            open: from,
            outgoing: closing.then(|| (self.sections.clone(), index)),
        });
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
