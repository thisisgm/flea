//! Short windows scroll only the form body; title and buttons retain their positions.
use super::{
    dialog::Focus,
    drawing::{field_y, Drawn, Rect},
    view::NetworkView,
};
use flea::ui_logic_network_shares::form::Protocol;

pub(super) fn card_pad(scale: f32) -> f32 {
    (17. * scale).round()
}

pub(super) fn protocol_well_y(scale: f32) -> f32 {
    (61. * scale).round()
}

pub(super) fn protocol_well_height(scale: f32) -> f32 {
    crate::controls::SegmentedTrack::height(crate::controls::SegmentMetrics::scaled(scale))
}

fn protocol_hit_top(scale: f32) -> f32 {
    let metrics = crate::controls::SegmentMetrics::scaled(scale);
    let extra = (metrics.hit_height() - metrics.thumb_h) / 2.;
    protocol_well_y(scale) - (extra - metrics.inset).max(0.)
}

pub(super) fn field_height(scale: f32) -> f32 {
    (15. * scale).ceil() * 2.
}

pub(super) fn button_top(height: f32, scale: f32) -> f32 {
    height - card_pad(scale) - crate::controls::button_height(14. * scale)
}

fn body_bottom(height: f32, scale: f32, status: Option<f32>) -> f32 {
    status.map_or_else(|| button_top(height, scale), |y| y - 3. * scale)
}

pub(super) fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        w: (a.x + a.w).min(b.x + b.w).max(x) - x,
        h: (a.y + a.h).min(b.y + b.h).max(y) - y,
    }
}

impl Rect {
    pub(super) fn with_hit_height(self) -> Self {
        let height = self.h.max(crate::controls::HIT_MIN);
        Self {
            y: self.y - (height - self.h) / 2.,
            h: height,
            ..self
        }
    }

    pub(super) fn has_pointer_room(self) -> bool {
        self.w >= crate::controls::HIT_MIN && self.h >= crate::controls::HIT_MIN
    }
}

impl NetworkView {
    pub(super) fn body_height(&self, height: f32) -> f32 {
        self.content_height().min((height - 16.).max(0.)).round()
    }

    /// Field and caption placement share one pitch with keyboard reveal.
    pub(super) fn field_rect(&self, focus: Focus, width: f32) -> Option<Rect> {
        let mut y = field_y(focus)?;
        if self.model.form.protocol != Protocol::Smb
            && matches!(focus, Focus::User | Focus::Password)
        {
            y -= 65.;
        }
        let s = self.scale;
        let pad = card_pad(s);
        let full = (width - 2. * pad).max(0.);
        let gap = (12. * s).round();
        let half = ((full - gap) / 2.).max(0.);
        Some(Rect {
            x: if focus == Focus::Port {
                pad + gap + half
            } else {
                pad
            },
            w: if matches!(focus, Focus::Host | Focus::Port) {
                half
            } else {
                full
            },
            y: (y * s).round(),
            h: if focus == Focus::Password {
                field_height(s).max(crate::controls::HIT_MIN)
            } else {
                field_height(s)
            },
        })
    }

    pub(super) fn password_hint(&self, field: Rect) -> Rect {
        let s = self.scale;
        let (above, gap) = if self.model.offers_remember() {
            (self.remember_row(field), 6. * s)
        } else {
            (field, 12. * s)
        };
        Rect {
            y: above.y + above.h + gap,
            h: 18. * s,
            ..field
        }
    }

    /// Remember password sits between the field and its hint, so both keep the card's whole width.
    pub(super) fn remember_row(&self, field: Rect) -> Rect {
        let s = self.scale;
        Rect {
            y: field.y + field.h + 6. * s,
            h: 30. * s,
            ..field
        }
    }

    /// What happens to the password on Connect, as the card says it.
    pub(crate) fn password_note(&self) -> &str {
        if self.model.remember && self.model.offers_remember() {
            &self.words.remember_hint
        } else {
            &self.words.password_hint
        }
    }

    /// The mount address under the hints.
    pub(super) fn address_line(&self, width: f32) -> Rect {
        let s = self.scale;
        Rect {
            x: card_pad(s),
            y: (523. + self.remember_growth()) * s,
            w: (width - 2. * card_pad(s)).max(0.),
            h: 18. * s,
        }
    }

    /// The card grows downward for Remember password, so the username being typed stays put.
    pub(super) fn card_top(&self, height: f32) -> f32 {
        let card = self.body_height(height);
        let rest = card.min(self.resting_height());
        ((height - rest) / 2.).min(height - card - 8.).round()
    }

    pub(super) fn scroll_limit(&self, height: f32) -> f32 {
        (self.content_height() - height).max(0.)
    }

    pub(super) fn fit_focus(&mut self) {
        if self.dimensions.1 <= 0. {
            return;
        }
        let s = self.scale;
        let height = self.body_height(self.dimensions.1);
        let max = self.scroll_limit(height);
        self.scroll = self.scroll.clamp(0., max);
        self.hand_scrolled = false;
        let start = protocol_hit_top(s);
        let status = self.pinned_status(height);
        let reserve = if status.is_none() { 12. * s } else { 1. };
        let end = body_bottom(height, s, status) - reserve;
        let (top, bottom) = match self.model.focus {
            Focus::Protocol(_) => (start, protocol_well_y(s) + protocol_well_height(s)),
            Focus::Tls => {
                let row = super::layout::form_fields::tls_row(self.dimensions.0, s);
                (row.y, row.y + row.h.max(crate::controls::HIT_MIN))
            }
            Focus::Discover | Focus::Cancel | Focus::Connect => {
                // Tabbing past the fields also reveals hints, the URI and any refusal.
                self.scroll = max;
                return;
            }
            focus => {
                let secret = matches!(focus, Focus::Password | Focus::Eye | Focus::Remember);
                let field = if secret { Focus::Password } else { focus };
                let Some(rect) = self.field_rect(field, self.dimensions.0) else {
                    return;
                };
                let top = rect.y - 19. * s;
                let below = |rect: Rect| rect.y + rect.h;
                let hint = self.password_hint(rect);
                let address = self
                    .model
                    .form
                    .uri()
                    .map_or(hint, |_| self.address_line(self.dimensions.0));
                // The password brings its hint and the address along; a very short body keeps the focused row alone.
                let bottom = [address, hint]
                    .map(below)
                    .into_iter()
                    .find(|bottom| secret && bottom - top <= end - start);
                match (bottom, focus) {
                    (Some(bottom), _) => (top, bottom),
                    (None, Focus::Remember) => {
                        let row = self.remember_row(rect).with_hit_height();
                        (row.y - 1., below(row))
                    }
                    _ => (top, below(rect.with_hit_height())),
                }
            }
        };
        self.scroll = self
            .scroll
            .min(top - start)
            .max(bottom - end)
            .clamp(0., max);
    }
}

impl Drawn {
    /// The body ends before the pinned message or the action row.
    pub fn body(&self) -> Option<Rect> {
        let y = protocol_hit_top(self.scale);
        let pad = card_pad(self.scale);
        let bottom = body_bottom(self.body_height, self.scale, self.status_y);
        self.card.map(|card| Rect {
            x: pad,
            y,
            w: (card.w - 2. * pad).max(0.),
            h: (bottom - y).max(0.),
        })
    }

    /// The body less any row its edges would cut, unless that row holds the focus.
    fn whole_rows(&self, body: Rect, start: (usize, usize, usize), view: &NetworkView) -> Rect {
        // A line's outer pixel is empty leading; a box is hidden with the pixel its border may snap to.
        let row = |rect: Rect, above: f32, edge: f32| {
            let top = rect.y - view.scroll;
            (top - above - edge, top + rect.h + edge)
        };
        let caption = 19. * self.scale;
        let mut rows: Vec<(f32, f32)> = self.text[start.0..]
            .iter()
            .map(|text| row(text.rect, 0., -1.))
            .chain(
                self.boxes[start.1..]
                    .iter()
                    .map(|paint| row(paint.rect, 0., 1.)),
            )
            .chain(
                self.fields
                    .iter()
                    .map(|(_, rect)| row(*rect, caption - 2., 1.)),
            )
            .collect();
        let (mut top, mut bottom) = (body.y, body.y + body.h);
        if view.scroll > 0. {
            rows.sort_by(|a, b| a.0.total_cmp(&b.0));
            for row in &rows {
                if row.0 < top && row.1 > top {
                    top = row.1;
                }
            }
        }
        if view.scroll < view.scroll_limit(self.body_height) {
            rows.sort_by(|a, b| b.1.total_cmp(&a.1));
            for row in &rows {
                if row.0 < bottom && row.1 > bottom {
                    bottom = row.0;
                }
            }
        }
        let focused = self.hits[start.2..]
            .iter()
            .find(|(focus, _)| *focus == view.model.focus)
            .map(|(_, rect)| (rect.y - view.scroll, rect.y + rect.h - view.scroll));
        if bottom <= top || focused.is_some_and(|row| row.0 < top - 1. || row.1 > bottom + 1.) {
            return body;
        }
        Rect {
            y: top,
            h: bottom - top,
            ..body
        }
    }

    pub(super) fn fit_body(&mut self, start: (usize, usize, usize), view: &NetworkView) {
        let Some(mut clip) = self.body() else {
            return;
        };
        let scroll = view.scroll;
        // A wheel or a thumb drag may stop anywhere; the keyboard's own scroll rests on whole rows.
        if !view.hand_scrolled && view.scroll_limit(self.body_height) > 0. {
            clip = self.whole_rows(clip, start, view);
        }
        self.shown = Some(clip);
        for text in &mut self.text[start.0..] {
            text.rect.y -= scroll;
            let own = text.clip.map(|mut r| {
                r.y -= scroll;
                r
            });
            text.clip = Some(intersect(own.unwrap_or(text.rect), clip));
        }
        for paint in &mut self.boxes[start.1..] {
            paint.rect.y -= scroll;
            paint.clip = Some(clip);
        }
        for (_, rect) in &mut self.fields {
            rect.y -= scroll;
        }
        for (_, rect) in &mut self.hits[start.2..] {
            rect.y -= scroll;
            *rect = intersect(*rect, clip);
        }
        self.hits.retain(|(_, rect)| rect.has_pointer_room());
    }
}

#[cfg(test)]
#[path = "responsive_tests.rs"]
mod responsive_tests;
