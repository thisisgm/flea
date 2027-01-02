//! Card geometry shared by visible layout and adjacent image preparation.
use super::*;

// The framed card's border_1, which insets the picture on every side.
pub(super) const BORDER: f64 = 1.;
// Minimum inner width for a floating media name bar so icon, filename and close stay legible.
const NAME_BAR_MIN_W: f64 = 280.;
// A scale held as f32 can put a whole device pixel just under its integer.
const SCALE_SLACK: f64 = 1. / 1024.;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    window: gpui::Size<Pixels>,
    pub(super) expanded: bool,
    tokens: rect::Tokens,
    device: f64,
    name_bar: bool,
    plugin_bar_min: f64,
}

impl Geometry {
    pub(super) fn with_name_bar(mut self, name_bar: bool) -> Self {
        self.name_bar = name_bar;
        self
    }

    pub(super) fn with_plugin_bar(mut self, min: f64) -> Self {
        self.name_bar = true;
        self.plugin_bar_min = min;
        self
    }

    pub(super) fn card(self, shape: &Shape) -> Bounds<Pixels> {
        let (w, h) = (f64::from(self.window.width), f64::from(self.window.height));
        let want = rect::surface_scaled(shape, w, h, self.expanded, self.tokens, self.device);
        self.centered(want.w, want.h)
    }

    /// Floating media card sized around the aspect-fitted media plus its name bar so no side strips appear.
    pub(super) fn card_for(
        self,
        shape: &Shape,
        body: Option<&Body>,
        refused: bool,
        zoomed: bool,
    ) -> Bounds<Pixels> {
        let base = self.card(shape);
        if !self.name_bar || self.expanded || refused {
            return base;
        }
        if let Some(body) = body.filter(|body| body.picture_path().is_some()) {
            if zoomed {
                let win_w = f64::from(self.window.width);
                let max_w = rect::card_span(win_w * self.tokens.fraction, win_w);
                return self.centered(max_w, f64::from(base.size.height));
            }
            return self.tight_picture_card(base, body);
        }
        if shape.kind == State::Video && shape.known && shape.w > 0. && shape.h > 0. {
            return self.tight_video_card(base, shape);
        }
        base
    }

    fn centered(self, want_w: f64, want_h: f64) -> Bounds<Pixels> {
        let (w, h) = (f64::from(self.window.width), f64::from(self.window.height));
        let (span_w, span_h) = (rect::card_span(want_w, w), rect::card_span(want_h, h));
        let at = |room, span| px(rect::card_origin(room, span) as f32);
        Bounds::new(
            point(at(w, span_w), at(h, span_h)),
            size(px(span_w as f32), px(span_h as f32)),
        )
    }

    fn tight_picture_card(self, base: Bounds<Pixels>, body: &Body) -> Bounds<Pixels> {
        let win_w = f64::from(self.window.width);
        let max_w = rect::card_span(win_w * self.tokens.fraction, win_w);
        let max_h = f64::from(base.size.height);
        let avail_w = (max_w - 2. * BORDER).max(1.);
        let avail_h = (max_h - 2. * BORDER).max(1.);
        let Some((_, fit, _)) =
            picture::fit_body(body, (avail_w, avail_h), self.device, self.tokens.bar, true)
        else {
            return base;
        };
        let bottom = if matches!(body, Body::Raw { .. }) {
            self.tokens.bar
        } else {
            0.
        };
        let min_w = NAME_BAR_MIN_W.max(self.plugin_bar_min).min(avail_w);
        let mut inner_w = fit.w.ceil().max(min_w).min(avail_w);
        let mut inner_h = (fit.h.ceil() + self.tokens.bar + bottom).min(avail_h);
        if let Some((_, settled, _)) =
            picture::fit_body(body, (inner_w, inner_h), self.device, self.tokens.bar, true)
        {
            inner_w = settled.w.ceil().max(min_w).min(avail_w);
            inner_h = (settled.h.ceil() + self.tokens.bar + bottom).min(avail_h);
        }
        self.centered(inner_w + 2. * BORDER, inner_h + 2. * BORDER)
    }

    fn tight_video_card(self, base: Bounds<Pixels>, shape: &Shape) -> Bounds<Pixels> {
        let strip = f64::from(crate::g2::media_preview::ink::size::STRIP);
        let avail_w = (f64::from(base.size.width) - 2. * BORDER).max(1.);
        let avail_h = (f64::from(base.size.height) - 2. * BORDER - self.tokens.bar - strip).max(1.);
        let scale = (avail_w / shape.w).min(avail_h / shape.h);
        if !scale.is_finite() || scale <= 0. {
            return base;
        }
        let fit_w = (shape.w * scale).round().clamp(1., avail_w);
        let fit_h = (shape.h * scale).round().clamp(1., avail_h);
        let inner_w = fit_w.max(NAME_BAR_MIN_W.min(avail_w)).min(avail_w);
        let inner_h = fit_h + self.tokens.bar + strip;
        self.centered(inner_w + 2. * BORDER, inner_h + 2. * BORDER)
    }
}

impl QuickLook {
    /// The card in window coordinates, for a window of this whole size.
    pub fn card(&self, window: gpui::Size<Pixels>) -> Bounds<Pixels> {
        self.card_with_plugin_bar(window, self.plugin_bar_min)
    }

    pub(super) fn card_with_plugin_bar(
        &self,
        window: gpui::Size<Pixels>,
        plugin_bar_min: f64,
    ) -> Bounds<Pixels> {
        let shape = self
            .subject
            .as_ref()
            .map_or(Shape::unknown(State::Unsupported), |s| s.shape);
        let body = self.subject.as_ref().map(|s| &s.body);
        let refused = self.svg.as_ref().and_then(|s| s.refusal).is_some();
        let mut geometry = self.card_geometry(window, self.device_scale);
        if self
            .plugin_pager()
            .is_some_and(|page| page.picture.is_some())
        {
            geometry = geometry.with_plugin_bar(plugin_bar_min);
        }
        let mut card = geometry.card_for(&shape, body, refused, self.zoom > 1.);
        card.origin.y += self.band;
        card
    }

    pub(super) fn picture_inset(&self) -> f64 {
        if !self.expanded
            && (self.name_bar.is_shown() || self.plugin_pager().is_some())
            && self.svg.as_ref().and_then(|s| s.refusal).is_none()
            && self
                .subject
                .as_ref()
                .is_some_and(|s| s.body.picture_path().is_some())
        {
            BORDER
        } else {
            0.
        }
    }

    pub(crate) fn media_box(
        &self,
        state: State,
        expanded: bool,
        window: &gpui::Window,
        face: &crate::list::Typeface,
    ) -> (u32, u32) {
        let scale = f64::from(window.scale_factor());
        let mut geometry = self.card_geometry(window.viewport_size(), scale);
        geometry.expanded = expanded;
        let type_scale = crate::g2::type_scale::TypeScale::at(face);
        geometry.tokens.bar = f64::from(super::look::bar_height(type_scale));
        let card = geometry.card(&Shape::unknown(state));
        let top = if self.name_bar.is_shown() {
            geometry.tokens.bar
        } else {
            0.
        };
        media_pixels(card, scale, expanded, top)
    }

    pub(super) fn card_geometry(&self, window: gpui::Size<Pixels>, device: f64) -> Geometry {
        Geometry {
            window: size(window.width, (window.height - self.band).max(px(0.))),
            expanded: self.expanded,
            tokens: rect::Tokens {
                bar: f64::from(super::look::bar_height(self.scale)),
                ..rect::TOKENS
            },
            device,
            name_bar: self.name_bar.is_shown(),
            plugin_bar_min: 0.,
        }
    }
}

/// The whole device pixels inside the card's border and above its strip, so a decoded frame never passes its slot.
pub(super) fn media_pixels(
    card: Bounds<Pixels>,
    scale: f64,
    expanded: bool,
    top_bar: f64,
) -> (u32, u32) {
    let border = if expanded { 0. } else { BORDER };
    let side = |length: f64| (((length - 2. * border) * scale + SCALE_SLACK) as u32).max(1);
    (
        side(f64::from(card.size.width)),
        side(
            f64::from(card.size.height)
                - top_bar
                - f64::from(crate::g2::media_preview::ink::size::STRIP),
        ),
    )
}

#[cfg(test)]
#[path = "name_bar_zoom_tests.rs"]
mod name_bar_zoom_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn geom(w: f32, h: f32, name_bar: bool) -> Geometry {
        Geometry {
            window: size(px(w), px(h)),
            expanded: false,
            tokens: rect::Tokens {
                bar: 30.,
                ..rect::TOKENS
            },
            device: 1.,
            name_bar,
            plugin_bar_min: 0.,
        }
    }

    #[test]
    fn name_bar_landscape_image_has_zero_horizontal_and_vertical_slack() {
        let g = geom(1280., 800., true);
        let shape = Shape {
            kind: State::Image,
            known: true,
            w: 1200.,
            h: 750.,
            orient: 1,
        };
        let body = Body::Image {
            path: "/photos/alpine.png".into(),
            w: 1200.,
            h: 750.,
        };
        let card = g.card_for(&shape, Some(&body), false, false);
        let inner_w = f64::from(card.size.width) - 2. * BORDER;
        let inner_h = f64::from(card.size.height) - 2. * BORDER;
        let (_, fit, _) = picture::fit_body(&body, (inner_w, inner_h), 1., 30., true).unwrap();
        assert_eq!(
            inner_w, fit.w,
            "card inner width matches fitted image width"
        );
        assert_eq!(
            inner_h,
            fit.h + 30.,
            "card inner height equals fitted image plus bar"
        );
        assert_eq!(fit.x, 0., "zero left/right pillarbox strip");
        assert_eq!(fit.y, 30., "image starts flush beneath header bar");
    }

    #[test]
    fn name_bar_skinny_portrait_keeps_legible_minimum_header_width() {
        let g = geom(1280., 800., true);
        let shape = Shape {
            kind: State::Image,
            known: true,
            w: 200.,
            h: 2000.,
            orient: 1,
        };
        let body = Body::Image {
            path: "/photos/strip.png".into(),
            w: 200.,
            h: 2000.,
        };
        let card = g.card_for(&shape, Some(&body), false, false);
        let inner_w = f64::from(card.size.width) - 2. * BORDER;
        let inner_h = f64::from(card.size.height) - 2. * BORDER;
        let (_, fit, _) = picture::fit_body(&body, (inner_w, inner_h), 1., 30., true).unwrap();
        assert_eq!(inner_w, NAME_BAR_MIN_W);
        assert_eq!(inner_h, fit.h + 30.);
    }

    #[test]
    fn name_bar_video_with_source_dimensions_tightens_card_width() {
        let g = geom(1280., 800., true);
        let shape = Shape {
            kind: State::Video,
            known: true,
            w: 1200.,
            h: 900.,
            orient: 1,
        };
        let strip = f64::from(crate::g2::media_preview::ink::size::STRIP);
        let card = g.card_for(&shape, None, false, false);
        let inner_w = f64::from(card.size.width) - 2. * BORDER;
        let inner_h = f64::from(card.size.height) - 2. * BORDER;
        let video_h = inner_h - 30. - strip;
        assert_eq!(inner_w, (video_h * 1200. / 900.).round());
        assert!(
            inner_w < 1048.,
            "4:3 video narrows card to eliminate pillarbox strips"
        );
    }

    #[test]
    fn name_bar_zoomed_small_and_wide_pictures_keep_usable_card_room_and_exact_fit() {
        for device in [1., 2.] {
            let mut g = geom(1280., 800., true);
            g.device = device;
            g.tokens.bar = 34.;
            for (w, h) in [
                (1., 1.),
                (16., 16.),
                (32., 32.),
                (64., 64.),
                (1200., 60.),
                (4000., 100.),
            ] {
                let shape = Shape {
                    kind: State::Image,
                    known: true,
                    w,
                    h,
                    orient: 1,
                };
                let body = Body::Image {
                    path: "/photos/sample.png".into(),
                    w,
                    h,
                };
                let tight = g.card_for(&shape, Some(&body), false, false);
                let zoomed = g.card_for(&shape, Some(&body), false, true);
                let inner_h = f64::from(zoomed.size.height) - 2. * BORDER;
                let viewport_h = inner_h - 2. * g.tokens.bar;
                assert!(
                    viewport_h > 400.,
                    "{w}x{h} at scale {device} keeps usable zoomed viewport height, got {viewport_h}"
                );
                let (_, tight_fit, _) = picture::fit_body(
                    &body,
                    (
                        f64::from(tight.size.width) - 2. * BORDER,
                        f64::from(tight.size.height) - 2. * BORDER,
                    ),
                    device,
                    g.tokens.bar,
                    true,
                )
                .unwrap();
                let (_, zoomed_fit, _) = picture::fit_body(
                    &body,
                    (f64::from(zoomed.size.width) - 2. * BORDER, inner_h),
                    device,
                    g.tokens.bar,
                    true,
                )
                .unwrap();
                assert_eq!(
                    zoomed_fit.h, tight_fit.h,
                    "{w}x{h} at scale {device} preserves fit height when zoomed"
                );
                assert!(
                    (zoomed_fit.w - tight_fit.w).abs() <= (w / h).ceil(),
                    "{w}x{h} at scale {device} preserves fit width within aspect rounding"
                );
            }
        }
    }
}
