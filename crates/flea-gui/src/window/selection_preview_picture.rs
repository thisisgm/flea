//! An animated GIF's moving layer, fitted inside the frame's border; the still is fitted::fitted.
use super::{Frame, Kind, SelectionPreview};
use flea::ui_logic_preview_core::{pixels::is_scalable_vector_name, thumbs};
use gpui::{canvas, div, prelude::*, px, AnyElement, Context, Corners, IntoElement, RenderImage};
use std::sync::Arc;

use super::render::FRAME_BORDER;

impl SelectionPreview {
    /// The drawn GIF's frame for this render, waking the next render when that frame's delay runs out.
    pub(crate) fn gif_frame(&mut self, cx: &mut Context<Self>) -> usize {
        let Some((generation, image)) = self.drawn.as_ref().and_then(|frame| {
            let image = frame
                .animation
                .as_ref()
                .filter(|image| image.frame_count() > 1)?;
            Some((frame.generation, Arc::clone(image)))
        }) else {
            self.gif = None;
            return 0;
        };
        crate::gif_clock::frame(&mut self.gif, generation, &image, cx)
    }
}

fn fitted(
    image: Arc<RenderImage>,
    at: usize,
    frame: &Frame,
    (width, height): (f32, f32),
    device: f32,
    selector: &'static str,
    painted: std::rc::Rc<std::cell::RefCell<super::frame_feedback::Frames>>,
) -> AnyElement {
    let generation = frame.generation;
    let size = image.size(0);
    let (w, h) = (size.width.0 as f64, size.height.0 as f64);
    let original = frame
        .facts
        .as_ref()
        .map_or((0., 0.), |m| (m.w as f64, m.h as f64));
    let limit = thumbs::preview_limit(
        frame.kind == Kind::Video,
        is_scalable_vector_name(&frame.subject.row.name),
        w,
        h,
        original.0,
        original.1,
    ) / f64::from(device);
    let fit = thumbs::fit_scale(
        (width - 2. * FRAME_BORDER).max(1.) as f64,
        (height - 2. * FRAME_BORDER).max(1.) as f64,
        w,
        h,
        limit,
    );
    let scale = fit as f32;
    let (drawn_w, drawn_h) =
        match crate::preview_quality::fitted_pixels(w, h, fit, limit, device.into()) {
            Some(own) => crate::preview_quality::own_size(own, device.into()),
            None => ((w as f32 * scale).round(), (h as f32 * scale).round()),
        };
    div()
        .debug_selector(move || selector.into())
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .debug_selector(move || format!("{selector}-image-{at}"))
                .w(px(drawn_w))
                .h(px(drawn_h))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let result = window.paint_image(
                                bounds,
                                bounds,
                                Corners::default(),
                                image,
                                at,
                                false,
                            );
                            painted.borrow_mut().animation =
                                Some(super::frame_feedback::AnimationPaint {
                                    generation,
                                    index: at,
                                    draw: window.current_draw_id(),
                                    error: result.err().map(|error| error.to_string()),
                                });
                        },
                    )
                    .size_full(),
                ),
        )
        .into_any_element()
}

/// An animated GIF's moving layer over its still, ready only with more than one frame of its own.
pub(crate) fn moving(
    frame: &Frame,
    at: usize,
    width: f32,
    height: f32,
    device: f32,
    painted: std::rc::Rc<std::cell::RefCell<super::frame_feedback::Frames>>,
) -> Option<AnyElement> {
    frame.animation.clone().and_then(|image| {
        (image.frame_count() > 1).then(|| {
            fitted(
                image,
                at,
                frame,
                (width, height),
                device,
                "column-preview-animation",
                painted,
            )
        })
    })
}
