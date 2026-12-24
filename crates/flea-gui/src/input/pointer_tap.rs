use super::Press;
use gpui::{Pixels, Point};

/// Whether a press that went down at `from` has left the 10 px slop a tap may slip inside.
pub(crate) fn past_slop(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let delta = to - from;
    f32::from(delta.x).powi(2) + f32::from(delta.y).powi(2) >= 100.
}

pub(crate) struct Tap {
    listing: usize,
    row: usize,
    name: Option<String>,
    base: usize,
}
impl crate::input::PaneInput {
    pub(in crate::input) fn tap_count(&mut self, press: &Press) -> usize {
        let count = press.event.click_count;
        let same = self.tap.as_ref().is_some_and(|tap| {
            tap.listing == press.listing && tap.row == press.row && tap.name == press.name
        });
        if count == 1 || self.tap.is_none() {
            self.tap = Some(Tap {
                listing: press.listing,
                row: press.row,
                name: press.name.clone(),
                base: 0,
            });
            count
        } else if same {
            count.saturating_sub(self.tap.as_ref().expect("first tap exists").base)
        } else {
            self.tap = Some(Tap {
                listing: press.listing,
                row: press.row,
                name: press.name.clone(),
                base: count,
            });
            0
        }
    }
}
