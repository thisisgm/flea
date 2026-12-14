//! Replace a column's first thumbnail in place with pixels for the actual device rect.
use super::*;
use flea::ui_logic_preview_core::{pixels::is_vector_name, thumbs};
use gpui::Window;
use std::time::Duration;

pub(crate) const RESIZE_QUIET_MS: u64 = 120;

#[derive(Default)]
pub(super) struct ResizeSettle {
    geometry: Option<[u32; 3]>,
    pub(super) due: u64,
    wake: Option<Task<()>>,
}

impl SelectionPreview {
    pub(super) fn full_quality(&self, cx: &gpui::App) -> bool {
        self.drawn
            .as_ref()
            .is_some_and(|frame| match &frame.mounted {
                Mounted::Pdf(pdf) => crate::preview_quality::pdf_ready(&pdf.read(cx).surface),
                Mounted::Media(Some(player)) => {
                    crate::preview_quality::media_ready(player.read(cx))
                }
                _ => !matches!(frame.kind, Kind::Image | Kind::Video) || frame.quality.ready,
            })
    }

    pub(super) fn picture_resize_settled(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = self.now(cx);
        let resize = &mut self.picture_resize;
        let geometry = [self.width, self.height, window.scale_factor()].map(f32::to_bits);
        let old = resize.geometry.replace(geometry);
        if self.list_drag_width.is_some() || old.is_some_and(|old| old != geometry) {
            resize.due = now + RESIZE_QUIET_MS;
        }
        if self.list_drag_width.is_some() {
            return false;
        }
        if now >= resize.due {
            return true;
        }
        if resize.wake.is_none() {
            let delay = Duration::from_millis(resize.due - now);
            resize.wake = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |view, cx| {
                    view.picture_resize.wake = None;
                    cx.notify();
                });
            }));
        }
        false
    }

    pub(super) fn refine_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(frame) = self.drawn.as_ref() else {
            return;
        };
        if frame.manual || !matches!(frame.kind, Kind::Image | Kind::Video) {
            return;
        }
        let facts = if self.mode == crate::window::startup::View::List {
            self.facts(frame, cx).len()
        } else if self.full_facts {
            3
        } else {
            1
        };
        let (width, height) =
            self.frame_size_with_transport(frame.kind, facts, self.shows_transport(frame));
        let Some(frame) = self.drawn.as_mut() else {
            return;
        };
        if let Mounted::Media(Some(player)) = &frame.mounted {
            let (w, h) = crate::preview_quality::physical(
                f64::from((width - 2.).max(1.)),
                f64::from((height - 2.).max(1.)),
                f64::from(window.scale_factor()),
            );
            player.update(cx, |player, _| player.resize(w, h));
            return;
        }
        let Some(image) = &frame.image else {
            return;
        };
        let seed = (frame.kind == Kind::Video).then(|| image.clone());
        let basis = frame.quality.basis.of(image);
        let Some(size) = refine_size(frame, (width, height), window.scale_factor()) else {
            return;
        };
        let version = (frame.subject.row.size, frame.subject.row.mtime);
        if let Some(Ok(image)) = frame.quality.poll_with_seed(
            frame.subject.path().into(),
            size,
            version,
            seed,
            window,
            cx,
        ) {
            if frame
                .image
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, &image))
            {
                frame.quality.basis.made(&image, basis);
                if let Some(old) = frame.image.replace(image) {
                    window.defer(cx, move |window, cx| cx.drop_image(old, Some(window)));
                }
                cx.notify();
            }
        }
    }

    /// A pending local JPEG asks for its sharp pixels at the meta reply, so they can land before any thumbnail.
    pub(super) fn early_picture(
        frame: &mut Frame,
        room: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if frame.image.is_some() || header_size(frame).is_none() {
            return;
        }
        let version = (frame.subject.row.size, frame.subject.row.mtime);
        let path: std::path::PathBuf = frame.subject.path().into();
        // Going back to a file draws its kept picture at once, when that picture still fits the room as drawn.
        let kept = crate::preview_quality::reuse::kept(&path, version)
            .map(|(size, _)| size)
            .filter(|&size| drawn_size(frame, size, room, window.scale_factor()) == size);
        let Some(size) = kept.or_else(|| refine_size(frame, room, window.scale_factor())) else {
            return;
        };
        if let Some(Ok(image)) = frame.quality.poll(path, size, version, window, cx) {
            frame.image = Some(image);
        }
    }
}

/// A local JPEG's upright size from the meta reply, read from the same header and Exif walk as its decoder.
fn header_size(frame: &Frame) -> Option<(f64, f64)> {
    let jpeg = std::path::Path::new(&frame.subject.row.name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["jpg", "jpeg", "jpe", "jfif"].contains(&ext.to_ascii_lowercase().as_str())
        });
    if frame.kind != Kind::Image || frame.manual || frame.remote || !jpeg {
        return None;
    }
    let facts = frame
        .facts
        .as_ref()
        .filter(|facts| facts.w > 0 && facts.h > 0)?;
    let (w, h) = (f64::from(facts.w), f64::from(facts.h));
    Some(if facts.orient >= 5 { (h, w) } else { (w, h) })
}

/// A local JPEG fits its header size until a thumbnail lands, then refinement keeps the drawn geometry.
fn refine_size(frame: &Frame, room: (f32, f32), scale: f32) -> Option<(u32, u32)> {
    let header = header_size(frame).map(|(w, h)| fitted((w, h), 1., room, scale));
    let own = frame.quality.ready
        && frame.quality.requested.as_ref().map(|request| request.size) == header;
    if let Some(size) = header.filter(|_| frame.image.is_none() || own) {
        return Some(size);
    }
    let drawn = frame.quality.basis.of(frame.image.as_ref()?);
    Some(drawn_size(frame, drawn, room, scale))
}

/// The device size a picture of `drawn` pixels refines to in this room, never past its source's own size.
fn drawn_size(frame: &Frame, drawn: (u32, u32), room: (f32, f32), scale: f32) -> (u32, u32) {
    let (w, h) = (f64::from(drawn.0), f64::from(drawn.1));
    let source = frame
        .facts
        .as_ref()
        .map_or((0., 0.), |meta| (meta.w as f64, meta.h as f64));
    let limit = thumbs::preview_limit(
        frame.kind == Kind::Video,
        is_vector_name(&frame.subject.row.name),
        w,
        h,
        source.0,
        source.1,
    );
    fitted((w, h), limit, room, scale)
}

fn fitted((w, h): (f64, f64), limit: f64, (width, height): (f32, f32), scale: f32) -> (u32, u32) {
    let limit = limit / f64::from(scale);
    let fit = thumbs::fit_scale(
        (width - 2.).max(1.) as f64,
        (height - 2.).max(1.) as f64,
        w,
        h,
        limit,
    );
    crate::preview_quality::fitted_pixels(w, h, fit, limit, scale.into()).unwrap_or_else(|| {
        crate::preview_quality::physical((w * fit).round(), (h * fit).round(), scale.into())
    })
}

#[cfg(test)]
#[gpui::test]
fn preview_geometry_change_waits_for_resize_settle_without_drag(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, cx| {
        let mut preview = SelectionPreview::new(
            Port::default(),
            Arc::new(crate::test_catalogs::english()),
            crate::list::Typeface::omarchy_default(),
            cx,
        );
        preview.width = 280.;
        preview.height = 600.;
        preview
    });
    window
        .update(cx, |preview, window, cx| {
            assert!(preview.picture_resize_settled(window, cx));
            preview.width += 20.;
            assert!(!preview.picture_resize_settled(window, cx));
            assert!(preview.picture_resize.wake.is_some());
        })
        .unwrap();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_millis(RESIZE_QUIET_MS - 1));
    window
        .update(cx, |preview, window, cx| {
            assert!(!preview.picture_resize_settled(window, cx));
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(1));
    cx.run_until_parked();
    window
        .update(cx, |preview, window, cx| {
            assert!(preview.picture_resize.wake.is_none());
            assert!(preview.picture_resize_settled(window, cx));
        })
        .unwrap();
}
