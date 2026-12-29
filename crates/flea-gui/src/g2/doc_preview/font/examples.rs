//! Markdown arrives with the sheet. A settled sheet asks once for the other languages.
//! Rotation only wakes every three seconds and during the short transition.
use super::*;
use crate::leaf::image_layer;
use gpui::{Bounds, ContentMask, Div};
use std::time::{Duration, Instant};

const SETTLE: Duration = Duration::from_millis(200);
const INTERVAL: Duration = Duration::from_secs(3);
const SLIDE: Duration = Duration::from_millis(220);

#[derive(Default, PartialEq, Eq)]
enum Batch {
    #[default]
    New,
    Pending(u64),
    Decoding(u64),
    Ready,
    Static,
}

#[derive(Default)]
pub(super) struct Examples {
    batch: Batch,
    pub(super) images: Vec<Decoded>,
    pub(super) index: usize,
    timer: Option<Task<()>>,
    began: Option<Instant>,
}

impl Examples {
    pub(super) fn owns(&self, id: u64) -> bool {
        self.batch == Batch::Pending(id)
    }

    pub(super) fn available(&self) -> bool {
        !self.images.is_empty()
    }

    pub(super) fn start(&mut self, first: Decoded) {
        self.images.push(first);
    }

    pub(super) fn freeze(&mut self) {
        self.pause();
        self.batch = Batch::Static;
    }

    pub(super) fn pause(&mut self) {
        self.timer = None;
        self.began = None;
    }
}

impl FontView {
    pub(super) fn clear_examples(&mut self) {
        let old = std::mem::take(&mut self.examples);
        if matches!(old.batch, Batch::Decoding(_)) {
            self.decode = None;
        }
        self.released
            .extend(old.images.into_iter().map(|(image, _)| image));
        self.placed = None;
    }

    fn example_band(&self) -> Option<(Bounds<Pixels>, usize)> {
        let (_, placed) = self.placed.as_ref()?;
        Some((placed.code?, placed.variant))
    }

    pub(super) fn prepare_examples(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.page.active
            || !self.visible
            || !window.is_visible()
            || self.example_band().is_none()
        {
            self.examples.pause();
            return;
        }
        if self.examples.batch == Batch::New
            && self.examples.timer.is_none()
            && self.decode.is_none()
            && let Some(ask) = self.page.examples()
        {
            self.examples.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = this.update(cx, |view, cx| {
                    view.examples.timer = None;
                    if let Some(host) = &view.host {
                        view.examples.batch = Batch::Pending(ask.id);
                        host.font_look(&ask);
                        cx.notify();
                    }
                });
            }));
        }
        if self.examples.batch != Batch::Ready {
            return;
        }
        if cx.reduce_motion() || !window.is_window_active() {
            self.examples.pause();
        } else if self.examples.timer.is_none() {
            self.examples.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(INTERVAL).await;
                let _ = this.update(cx, |view, cx| {
                    let examples = &mut view.examples;
                    examples.timer = None;
                    if !cx.reduce_motion() {
                        examples.index = (examples.index + 1) % examples.images.len();
                        examples.began = Some(cx.background_executor().now());
                        cx.notify();
                    }
                });
            }));
        }
    }

    pub(super) fn answer_examples(&mut self, reply: Reply, cx: &mut Context<Self>) {
        // A file may be replaced at the same path while we wait for the sheet to settle.
        let same_face = self
            .page
            .look
            .as_ref()
            .is_some_and(|sheet| sheet.reply.revision == reply.revision);
        if !same_face || reply.err.is_some() || reply.files.len() != font::MORE_EXAMPLES {
            self.examples.batch = Batch::Static;
            return;
        }
        let id = reply.id;
        self.examples.batch = Batch::Decoding(id);
        let job = lines::decode(reply.files, lines::Batch::Code, cx);
        self.decode = Some(cx.spawn(async move |this, cx| {
            let images = job.await;
            let _ = this.update(cx, |view, cx| {
                view.decode = None;
                if view.examples.batch != Batch::Decoding(id) {
                    return;
                }
                if let Some(images) = images {
                    view.examples.images.extend(images);
                    view.examples.batch = Batch::Ready;
                } else {
                    view.examples.batch = Batch::Static;
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn example_layers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        if self.window_events.is_none() {
            self.window_events = Some([
                cx.observe_window_visibility(window, |view, _, _, cx| {
                    view.examples.pause();
                    cx.notify();
                }),
                cx.observe_window_activation(window, |view, window, cx| {
                    if !window.is_window_active() {
                        view.examples.pause();
                    }
                    cx.notify();
                }),
            ]);
        }
        if !self.examples.available() || !self.drawn() {
            return Vec::new();
        }
        let current = self.examples.index;
        let mut layers = Vec::with_capacity(2);
        if let Some(began) = self.examples.began
            && self.visible
            && self.page.active
            && window.is_window_active()
            && !cx.reduce_motion()
        {
            let elapsed = window.frame_time().saturating_duration_since(began);
            if elapsed < SLIDE {
                let count = self.examples.images.len();
                let previous = (current + count - 1) % count;
                let progress = 1. - (1. - elapsed.as_secs_f32() / SLIDE.as_secs_f32()).powi(3);
                let shift = 16. * self.theme.size_ratio as f32;
                if progress < 0.5 {
                    layers.push(layer(cx, previous, -shift * progress, 1. - 2. * progress));
                }
                layers.push(layer(cx, current, shift * (1. - progress), progress));
                window.request_animation_frame();
                return layers;
            }
            self.examples.began = None;
        }
        layers.push(layer(cx, current, 0., 1.));
        layers
    }
}

fn layer(cx: &Context<FontView>, index: usize, offset: f32, opacity: f32) -> Div {
    let view = cx.entity();
    image_layer(opacity, move |bounds, window, cx| {
        let view = view.read(cx);
        let Some((band, frame)) = view.example_band() else {
            return;
        };
        let Some((image, _)) = view.examples.images.get(index) else {
            return;
        };
        let band = Bounds::new(bounds.origin + band.origin, band.size);
        view.paint_filename(band, index, offset, window);
        let (band, mut rect) = view.editor_text(band, image, frame, window);
        rect.origin.x = window.pixel_snap(rect.origin.x + px(offset));
        if window
            .content_mask()
            .bounds
            .intersect(&band)
            .intersect(&rect)
            .is_empty()
        {
            return;
        }
        window.with_content_mask(Some(ContentMask { bounds: band }), |window| {
            let _ = window.paint_image(
                rect,
                rect,
                Default::default(),
                Arc::clone(image),
                frame,
                false,
            );
        });
    })
    // Use the sheet's origin. An unanchored absolute child follows the full-height sheet.
    .absolute()
    .inset_0()
    .debug_selector(|| "font-code-layer".into())
}

#[cfg(test)]
#[path = "examples_tests.rs"]
mod tests;
