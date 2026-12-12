//! Keep the two-line refusal above the actions when the form scrolls.
use super::{
    drawing::{Drawn, Rect, HEIGHT},
    view::NetworkView,
};
use gpui::{px, Window};

/// Two 18px rows at y 544 and 562, then 22px of air above the buttons: the card grows 39px, from 610 to 649.
const STATUS_GROWTH: f32 = 39.;

impl Drawn {
    pub(super) fn layout_status(&mut self, view: &NetworkView, window: &Window) {
        let (Some(key), Some(card)) = (view.model.status, self.card) else {
            return;
        };
        let text = view.catalog.tr_args(key, &[&view.model.detail]);
        // The sign-in invitation is not a failure: muted, with no alert mark, from the fields' own left edge.
        let invited = key == super::mount::GUEST_EMPTY;
        let (x, ink) = if invited {
            (17., view.palette.muted)
        } else {
            (38., view.palette.error_on_surface)
        };
        let s = view.scale;
        let x = x * s;
        let width = card.w - 17. * s - x;
        let mut remaining = text.as_str();
        for line in 0..2 {
            let start = self.text.len();
            self.label(
                remaining,
                Rect {
                    x,
                    y: self.status_y.unwrap_or(544. * s) + line as f32 * 18. * s,
                    w: width.max(0.),
                    h: 18. * s,
                },
                ink,
                12.,
                false,
                window,
            );
            let shaped = self.text.pop().unwrap();
            let mut end = shaped
                .run
                .line()
                .closest_index_for_x(px(width.max(0.)))
                .min(remaining.len());
            while !remaining.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            if end < remaining.len() && line == 0 {
                if let Some(space) = remaining[..end].rfind(char::is_whitespace) {
                    end = space;
                }
            }
            if end == remaining.len() {
                self.text.push(shaped);
                break;
            }
            let label = if line == 1 {
                format!("{}…", remaining[..end].trim_end())
            } else {
                remaining[..end].into()
            };
            self.label(&label, shaped.rect, shaped.ink, 12., false, window);
            debug_assert_eq!(self.text.len(), start + 1);
            remaining = remaining[end..].trim_start();
        }
    }
}
impl NetworkView {
    /// Keep the board's 22 px gap above the buttons. If even one caption and
    /// field cannot fit, leave the message in the scrollable content.
    pub(super) fn pinned_status(&self, height: f32) -> Option<f32> {
        let top = height - (47. + 22. + 36.) * self.scale;
        (self.model.status.is_some() && top >= (61. + 19. + 30. + 3.) * self.scale).then_some(top)
    }

    pub(super) fn status_growth(&self) -> f32 {
        if self.model.status.is_some() {
            STATUS_GROWTH
        } else {
            0.
        }
    }
    pub(super) fn content_height(&self) -> f32 {
        (HEIGHT + self.status_growth()) * self.scale
    }
}
