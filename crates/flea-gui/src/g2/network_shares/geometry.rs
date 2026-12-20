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
    (18. * scale).ceil() * 2.
}

pub(super) fn field_height(scale: f32) -> f32 {
    (15. * scale).ceil() * 2.
}

pub(super) fn button_top(height: f32, scale: f32) -> f32 {
    height - card_pad(scale) - field_height(scale)
}

fn body_bottom(height: f32, scale: f32, status: Option<f32>) -> f32 {
    status.map_or_else(|| button_top(height, scale), |y| y - 3. * scale)
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        w: (a.x + a.w).min(b.x + b.w).max(x) - x,
        h: (a.y + a.h).min(b.y + b.h).max(y) - y,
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
            h: field_height(s),
        })
    }

    pub(super) fn password_hint(&self, field: Rect) -> Rect {
        Rect {
            y: field.y + field.h + 12. * self.scale,
            h: 18. * self.scale,
            ..field
        }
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
        let start = protocol_well_y(s);
        let status = self.pinned_status(height);
        let reserve = if status.is_none() { 12. * s } else { 0. };
        let end = body_bottom(height, s, status) - reserve;
        let (top, bottom) = match self.model.focus {
            Focus::Protocol(_) => (start, start + protocol_well_height(s)),
            Focus::Tls => (481. * s, 511. * s),
            Focus::Discover | Focus::Cancel | Focus::Connect => {
                // Tabbing past the fields also reveals hints, the URI and any refusal.
                self.scroll = max;
                return;
            }
            focus => {
                let Some(rect) = self.field_rect(focus, self.dimensions.0) else {
                    return;
                };
                let top = rect.y - 19. * s;
                let mut bottom = rect.y + rect.h;
                if focus == Focus::Password {
                    let hint = self.password_hint(rect);
                    // In a very short body the field takes precedence over its hint.
                    if hint.y + hint.h - top <= end - start {
                        bottom = hint.y + hint.h;
                    }
                }
                (top, bottom)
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
        let y = protocol_well_y(self.scale);
        let pad = card_pad(self.scale);
        let bottom = body_bottom(self.body_height, self.scale, self.status_y);
        self.card.map(|card| Rect {
            x: pad,
            y,
            w: (card.w - 2. * pad).max(0.),
            h: (bottom - y).max(0.),
        })
    }

    pub(super) fn fit_body(&mut self, start: (usize, usize, usize), scroll: f32) {
        let Some(clip) = self.body() else {
            return;
        };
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
        for (_, rect) in &mut self.hits[start.2..] {
            rect.y -= scroll;
            *rect = intersect(*rect, clip);
        }
    }
}

#[cfg(test)]
#[path = "responsive_tests.rs"]
mod responsive_tests;
