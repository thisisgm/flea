//! Card geometry shared by visible layout and adjacent image preparation.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    window: gpui::Size<Pixels>,
    expanded: bool,
    tokens: rect::Tokens,
    device: f64,
}

impl Geometry {
    pub(super) fn card(self, shape: &Shape) -> Bounds<Pixels> {
        let (w, h) = (f64::from(self.window.width), f64::from(self.window.height));
        let want = rect::surface_scaled(shape, w, h, self.expanded, self.tokens, self.device);
        let (span_w, span_h) = (rect::card_span(want.w, w), rect::card_span(want.h, h));
        let at = |room, span| px(rect::card_origin(room, span) as f32);
        Bounds::new(
            point(at(w, span_w), at(h, span_h)),
            size(px(span_w as f32), px(span_h as f32)),
        )
    }
}

impl QuickLook {
    pub fn card(&self, window: gpui::Size<Pixels>) -> Bounds<Pixels> {
        let shape = self
            .subject
            .as_ref()
            .map_or(Shape::unknown(State::Unsupported), |s| s.shape);
        self.card_geometry(window, self.device_scale).card(&shape)
    }

    pub(super) fn card_geometry(&self, window: gpui::Size<Pixels>, device: f64) -> Geometry {
        Geometry {
            window,
            expanded: self.expanded,
            tokens: rect::Tokens {
                bar: f64::from(self.scale.bar),
                ..rect::TOKENS
            },
            device,
        }
    }
}
