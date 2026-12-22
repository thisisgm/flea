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
        let bottom = field.y + field.h;
        let room = button_top(self.body_height(self.dimensions.1), s) - bottom - 8.;
        let height = room.clamp(16. * s, 18. * s);
        let gap = (room - height).clamp(0.5, 12. * s);
        Rect {
            y: bottom + gap,
            h: height,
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
        let start = protocol_hit_top(s);
        let status = self.pinned_status(height);
        let reserve = if status.is_none() { 12. * s } else { 0. };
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
                let focus = if focus == Focus::Eye {
                    Focus::Password
                } else {
                    focus
                };
                let Some(rect) = self.field_rect(focus, self.dimensions.0) else {
                    return;
                };
                let top = rect.y - 19. * s;
                let target = rect.with_hit_height();
                let mut bottom = target.y + target.h;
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
