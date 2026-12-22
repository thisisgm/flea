//! Quick Look's image fit, physical decode request and zoomed picture viewport.
use super::{
    bar::{self, Name},
    body::{fit_own, fit_painted, fit_rounded, Fit},
    card::text,
    look::Look,
    scroller::View,
    Body, QuickLook, RasterState, Subject,
};
use flea::ui_logic_preview_core::keys::ZOOM_STEP;
use gpui::{
    div, img, point, prelude::*, px, size, AnyElement, Bounds, Context, ObjectFit, Pixels, Window,
};
use std::path::Path;

impl QuickLook {
    pub(super) fn picture_fit(&self, w: f64, h: f64) -> Option<(&Path, Fit, (f64, f64))> {
        fit_body(
            &self.subject.as_ref()?.body,
            (w, h),
            self.device_scale,
            f64::from(super::look::bar_height(self.scale)),
        )
    }

    /// The destination shared by paint, scrolling and pointer anchoring.
    pub(super) fn picture_size(&self, fit: &Fit, source: (f64, f64)) -> (f64, f64) {
        let device = self.device_scale;
        let align = |side: f64| {
            // Destination alignment is independent of the decoder's raster limits.
            let logical = (side * self.zoom * device).ceil() / device;
            f64::from(logical as f32)
        };
        if self.zoom == 1. {
            let own = crate::preview_quality::own_size((source.0 as u32, source.1 as u32), device);
            if own == (fit.w as f32, fit.h as f32) {
                return (f64::from(own.0), f64::from(own.1));
            }
        }
        (align(fit.w), align(fit.h))
    }

    pub(super) fn picture_raster(
        &mut self,
        w: f64,
        h: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> RasterState {
        let next = self
            .picture_fit(w, h)
            .map(|(path, f, source)| (path.to_path_buf(), f, source));
        match next {
            Some((path, f, source)) => self.picture_image(&path, f.w, f.h, source, window, cx),
            None => RasterState::default(),
        }
    }

    pub(super) fn picture_viewport(&self, card: Bounds<Pixels>) -> Option<View> {
        if self.zoom <= 1. {
            return None;
        }
        let w = f64::from(f32::from(card.size.width));
        let h = f64::from(f32::from(card.size.height));
        let (_, fit, source) = self.picture_fit(w, h)?;
        let (pw, ph) = self.picture_size(&fit, source);
        let top = if matches!(self.subject.as_ref()?.body, Body::Link { .. }) {
            super::look::bar_height(self.scale)
        } else {
            0.
        };
        let height = h - f64::from(top + super::look::bar_height(self.scale));
        Some(View {
            bounds: Bounds::new(
                card.origin + point(px(0.), px(top)),
                size(card.size.width, px(height as f32)),
            ),
            content_w: w.max(pw),
            content_h: height.max(ph),
            sideways: true,
        })
    }

    pub(super) fn picture_action(&mut self, action: &str, cx: &mut Context<Self>) -> bool {
        if !self.shows_picture() {
            return false;
        }
        if action == "previewBackground" {
            if !self.svg_refused() {
                self.cycle_backdrop(cx);
            }
            return true;
        }
        let next = match action {
            "zoomIn" => flea::ui_logic_preview_core::keys::zoom_step(self.zoom, 1),
            "zoomOut" => flea::ui_logic_preview_core::keys::zoom_step(self.zoom, -1),
            "zoomFit" => 1.,
            _ => return false,
        };
        // The next frame centres the new viewport on this point: a key runs inside the window's own update, so no window is borrowed here.
        let anchor = self.scroll.centre();
        if self.zoom_to(next) {
            self.scroll.anchor = (self.zoom > 1.).then_some(anchor);
            cx.notify();
        }
        true
    }

    /// The one way the picture's zoom changes, for a key and a pinch alike; false when it stays.
    pub(super) fn zoom_to(&mut self, next: f64) -> bool {
        // Drop roundoff before choosing the fit viewport or a decode rung.
        let rung = (next / ZOOM_STEP).round() * ZOOM_STEP;
        let next = if (next - rung).abs() <= 1e-6 {
            rung
        } else {
            next
        };
        // As in PreviewImage.qml, a picture without its first frame cannot zoom in.
        if next == self.zoom || (next > 1. && !self.svg.as_ref().is_some_and(|s| s.image.is_some()))
        {
            return false;
        }
        if next <= 1. {
            self.scroll.anchor = None;
            self.scroll.x = 0.;
            self.scroll.y = 0.;
            self.scroll.pan = None;
            self.scroll.view = None;
        }
        self.zoom = next;
        true
    }

    /// An animated picture's frame on the shared clock; the file's own path keys it, so a zoom re-decode keeps the loop.
    pub(super) fn picture_frame(
        &mut self,
        raster: &RasterState,
        w: f64,
        h: f64,
        cx: &mut Context<Self>,
    ) -> usize {
        let image = raster
            .image
            .as_ref()
            .filter(|image| image.frame_count() > 1);
        let Some((image, (path, _, _))) = image.zip(self.picture_fit(w, h)) else {
            self.gif = None;
            return 0;
        };
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(path, &mut hasher);
        let key = std::hash::Hasher::finish(&hasher);
        let image = std::sync::Arc::clone(image);
        crate::gif_clock::frame(&mut self.gif, key, &image, cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn picture_parts(
        &self,
        subject: &Subject,
        w: f64,
        h: f64,
        raster: &RasterState,
        frame: usize,
        look: &Look,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some((path, fit, source)) = self.picture_fit(w, h) else {
            return Vec::new();
        };
        let mut parts = Vec::new();
        let top = if let Body::Link { target, .. } = &subject.body {
            let name = Name {
                text: &subject.name,
                hidden: subject.hidden,
                tail: Some((target, look.meta)),
            };
            parts.push(bar::bar(
                subject.mark_with_languages(self.languages),
                name,
                None,
                true,
                look,
                self,
                cx,
            ));
            f64::from(super::look::bar_height(self.scale))
        } else {
            0.
        };
        let (pw, ph) = self.picture_size(&fit, source);
        let (x, y) = if let Some(view) = self.scroll.view.filter(|_| self.zoom > 1.) {
            (
                (view.content_w - pw) / 2. - self.scroll.x,
                top + (view.content_h - ph) / 2. - self.scroll.y,
            )
        } else {
            (fit.x, fit.y)
        };
        let mut picture = div()
            .absolute()
            .left(px(x as f32))
            .top(px(y as f32))
            .w(px(pw as f32))
            .h(px(ph as f32))
            .children(self.painted_bounds(|observed, bounds| observed.picture = Some(bounds)))
            .debug_selector(|| "pv1-picture".into());
        let backdrop = self.picture_backdrop(look);
        if let Some(image) = raster.image.clone() {
            picture =
                super::backdrop::under(picture, &backdrop, self.zoom, (pw as f32, ph as f32), look);
            if crate::bench_thumbs::enabled() {
                let path = path.to_string_lossy().into_owned();
                let decoded = image.size(0);
                let edge = i64::from(decoded.width.0.max(decoded.height.0));
                let marked = edge == i64::from(crate::bench_thumbs::PREVIEW_EDGE);
                picture = picture.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let painted = window
                                .paint_image(
                                    bounds,
                                    bounds,
                                    gpui::Corners::default(),
                                    image,
                                    frame,
                                    false,
                                )
                                .is_ok();
                            if painted && marked {
                                crate::bench_thumbs::painted(
                                    "preview",
                                    &path,
                                    (decoded.width.0 as u32, decoded.height.0 as u32),
                                    bounds,
                                    window,
                                );
                            }
                        },
                    )
                    .size_full(),
                );
            } else if image.frame_count() > 1 {
                // gpui's img stops an animation under reduce motion and in an inactive window; the file's own frames play on.
                picture = picture.child(
                    div()
                        .size_full()
                        .debug_selector(move || format!("pv1-picture-frame-{frame}"))
                        .child(
                            gpui::canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    let _ = window.paint_image(
                                        bounds,
                                        bounds,
                                        gpui::Corners::default(),
                                        image,
                                        frame,
                                        false,
                                    );
                                },
                            )
                            .size_full(),
                        ),
                );
            } else {
                picture = picture.child(img(image).size_full().object_fit(ObjectFit::Fill));
            }
        }
        // The zoom strip is outside the clipped viewport and never covered by the picture.
        let caption = if self.zoom > 1. {
            Some(format!("{}%", (self.zoom * 100.).round() as u32))
        } else if let Body::Raw { caption, .. } = &subject.body {
            Some(caption.clone())
        } else {
            None
        };
        let bottom = if caption.is_some() {
            super::look::bar_height(self.scale)
        } else {
            0.
        };
        let content = div()
            .absolute()
            .top(px(top as f32))
            .left_0()
            .right_0()
            .bottom(px(bottom))
            .overflow_hidden()
            .children(self.painted_bounds(|observed, bounds| observed.surface = Some(bounds)))
            .debug_selector(|| "pv1-surface".into())
            .child(
                div()
                    .absolute()
                    .top(px(-top as f32))
                    .size_full()
                    .child(picture),
            )
            .children(self.scroll.bars(look));
        parts.push(content.into_any_element());
        if let Some(pill) = self.backdrop_pill(&backdrop, bottom, look) {
            parts.push(pill.into_any_element());
        }
        if let Some(caption) = caption {
            let ground = if self.zoom > 1. {
                look.surface
            } else {
                look.background
            };
            let label = text(
                &caption,
                self.scale.caption,
                if self.zoom > 1. {
                    look.foreground
                } else {
                    look.muted
                },
            );
            #[cfg(test)]
            let label = label.debug_selector(|| caption);
            parts.push(
                div()
                    .debug_selector(|| "pv1-caption".into())
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(super::look::bar_height(self.scale)))
                    .bg(ground)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(label)
                    .into_any_element(),
            );
        }
        parts
    }
}

pub(super) fn fit_body(
    body: &Body,
    (w, h): (f64, f64),
    device: f64,
    bar: f64,
) -> Option<(&Path, Fit, (f64, f64))> {
    let (path, sw, sh, top, bottom, painted) = match body {
        Body::Image { path, w, h } => (path, *w, *h, 0., 0., false),
        Body::Link { path, w, h, .. } => (path, *w, *h, bar, 0., true),
        Body::Raw { path, w, h, .. } => (path, *w, *h, 0., bar, false),
        _ => return None,
    };
    let room_h = h - top - bottom;
    let vector = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(flea::ui_logic_preview_core::pixels::is_scalable_vector_name);
    // A raster draws one source pixel per device pixel at most; only zoom enlarges it.
    let own = (!vector && sw >= 1. && sh >= 1.)
        .then(|| crate::preview_quality::own_size((sw as u32, sh as u32), device))
        .and_then(|(ow, oh)| fit_own(w, room_h, ow.into(), oh.into()));
    let (fit_w, fit_h) = if vector {
        (sw, sh)
    } else {
        (sw / device, sh / device)
    };
    let minimum = device.recip();
    let mut fit = match own {
        Some(own) => own,
        None if painted => fit_painted(w, room_h, fit_w, fit_h, vector, minimum)?,
        None => fit_rounded(w, room_h, fit_w, fit_h, vector, minimum)?,
    };
    fit.y += top;
    Some((path, fit, (sw, sh)))
}

pub(super) fn target(
    fit: (f64, f64),
    source: (f64, f64),
    scale: f64,
    zoom: f64,
    vector: bool,
) -> (u32, u32) {
    let size = flea::ui_logic_preview_core::pixels::decode_size(
        fit.0 * zoom,
        fit.1 * zoom,
        scale,
        source.0,
        source.1,
        vector,
    );
    crate::bench_thumbs::preview_size(source, size)
}
