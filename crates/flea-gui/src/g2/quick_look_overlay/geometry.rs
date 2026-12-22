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

    pub(crate) fn media_box(
        &self,
        state: State,
        window: &gpui::Window,
        face: &crate::list::Typeface,
    ) -> (u32, u32) {
        let scale = f64::from(window.scale_factor());
        let mut geometry = self.card_geometry(window.viewport_size(), scale);
        let type_scale = crate::g2::type_scale::TypeScale::at(face);
        geometry.tokens.bar = f64::from(super::look::bar_height(type_scale));
        let card = geometry.card(&Shape::unknown(state));
        media_pixels(card, scale)
    }

    pub(super) fn card_geometry(&self, window: gpui::Size<Pixels>, device: f64) -> Geometry {
        Geometry {
            window,
            expanded: self.expanded,
            tokens: rect::Tokens {
                bar: f64::from(super::look::bar_height(self.scale)),
                ..rect::TOKENS
            },
            device,
        }
    }
}

pub(super) fn media_pixels(card: Bounds<Pixels>, scale: f64) -> (u32, u32) {
    crate::preview_quality::physical(
        f64::from(card.size.width),
        f64::from(card.size.height) - f64::from(crate::g2::media_preview::ink::size::STRIP),
        scale,
    )
}
