//! A touchpad pinch over a picture (#505), or ctrl and the wheel: the zoom follows, and the point under the pointer stays put.
use super::{body::Fit, Body, QuickLook};
use flea::ui_logic_preview_core::keys::{ZOOM_MAX, ZOOM_MIN, ZOOM_STEP};
use gpui::{Bounds, Context, Pixels, Point, ScrollDelta, TouchPhase};

fn f(value: Pixels) -> f64 {
    f64::from(f32::from(value))
}

/// Apply the change in finger scale to the current zoom, discarding zoom overshoot at either end.
fn scaled(zoom: f64, scale: &mut f64, delta: f64) -> f64 {
    let next_scale = *scale + delta;
    if next_scale <= 0. {
        // Restart from fit if the gesture collapses, so the next outward move zooms immediately.
        *scale = 1.;
        return ZOOM_MIN;
    }
    let next = zoom * (next_scale / *scale);
    *scale = next_scale;
    next.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// One wheel turn's zoom factor: a notch (three lines) or 48 touchpad pixels is one key step up from the fit, and up zooms in.
pub(super) fn wheel_factor(delta: ScrollDelta) -> f64 {
    let travel = match delta {
        ScrollDelta::Lines(lines) => f64::from(lines.y) / 3.,
        ScrollDelta::Pixels(pixels) => f(pixels.y) / 48.,
    };
    (1. + ZOOM_STEP).powf(travel)
}

impl QuickLook {
    pub(super) fn shows_picture(&self) -> bool {
        self.subject.as_ref().is_some_and(|s| {
            matches!(
                s.body,
                Body::Image { .. } | Body::Link { .. } | Body::Raw { .. }
            )
        })
    }

    pub(super) fn picture_pinch(
        &mut self,
        phase: TouchPhase,
        delta: f32,
        at: Point<Pixels>,
        card: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.shows_picture() || phase == TouchPhase::Ended {
            self.pinch = None;
            return;
        }
        // A pinch that began elsewhere, its start unseen, scales from the zoom it finds.
        let mut scale = match (phase, self.pinch) {
            (TouchPhase::Moved, Some(pinch)) => pinch,
            _ => 1.,
        };
        let next = scaled(self.zoom, &mut scale, f64::from(delta));
        self.pinch = Some(scale);
        self.zoom_about(next, at, card, cx);
    }

    /// Ctrl and the wheel over a picture, for a mouse without a pinch; false when no picture shows, so the wheel scrolls.
    pub(super) fn picture_wheel(
        &mut self,
        delta: ScrollDelta,
        at: Point<Pixels>,
        card: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let factor = wheel_factor(delta);
        if factor == 1. || !self.shows_picture() {
            return false;
        }
        let next = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        self.zoom_about(next, at, card, cx);
        true
    }

    /// Zooms to `next` with the picture point under `at` kept where it is.
    fn zoom_about(
        &mut self,
        next: f64,
        at: Point<Pixels>,
        card: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let device = self.svg.as_ref().map_or(1., |picture| picture.scale);
        let Some((_, fit, _)) = self.picture_fit(f(card.size.width), f(card.size.height), device)
        else {
            return;
        };
        let (px, py) = self.picture_point(at, card, &fit);
        if !self.zoom_to(next) {
            return;
        }
        if let Some(view) = self.picture_viewport(card, device) {
            // The new content places the picture centred, as picture_parts draws it.
            let (pw, ph) = (fit.w * next, fit.h * next);
            self.scroll.anchor = None;
            self.scroll.x = (view.content_w - pw) / 2. + px * pw - f(at.x - view.bounds.origin.x);
            self.scroll.y = (view.content_h - ph) / 2. + py * ph - f(at.y - view.bounds.origin.y);
            self.scroll.fit(view);
        }
        cx.notify();
    }

    /// Where `at` falls on the picture as drawn now, as fractions of its width and height.
    fn picture_point(&self, at: Point<Pixels>, card: Bounds<Pixels>, fit: &Fit) -> (f64, f64) {
        let (pw, ph) = (fit.w * self.zoom, fit.h * self.zoom);
        let (x, y) = match self.scroll.view.filter(|_| self.zoom > 1.) {
            Some(view) => (
                (f(at.x - view.bounds.origin.x) + self.scroll.x - (view.content_w - pw) / 2.) / pw,
                (f(at.y - view.bounds.origin.y) + self.scroll.y - (view.content_h - ph) / 2.) / ph,
            ),
            None => (
                (f(at.x - card.origin.x) - fit.x) / fit.w,
                (f(at.y - card.origin.y) - fit.y) / fit.h,
            ),
        };
        (x.clamp(0., 1.), y.clamp(0., 1.))
    }
}

#[cfg(test)]
#[path = "pinch_tests.rs"]
mod tests;
