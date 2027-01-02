use super::{Key, QuickLook};
use crate::g2::quick_look_overlay::{Body, Event, Shape, State, SvgPicture};
use gpui::Context;
use std::sync::atomic::Ordering;

impl QuickLook {
    pub(in crate::g2::quick_look_overlay) fn refine_picture(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.raster_in_flight || self.raster.is_some() {
            return;
        }
        let Some(picture) = self.svg.as_mut().filter(|picture| picture.image.is_some()) else {
            return;
        };
        if picture.quality.ready {
            return;
        }
        let size = picture.size;
        let version = (self.raster_latest.load(Ordering::SeqCst), 0);
        let path = picture.path.clone();
        if let Some(Ok(image)) = picture.quality.poll(path, size, version, window, cx) {
            let key = picture
                .quality
                .identity
                .map(|id| Key::new(&picture.path, size, id));
            picture.quality.ready = false;
            self.land_refinement(image, key, cx);
        }
    }

    pub(in crate::g2::quick_look_overlay) fn reopen_raster(&mut self, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.as_ref().filter(|subject| {
            subject.state == State::Image
                && subject.mode & 0o170000 != 0o120000
                && !flea::ui_logic_preview_core::kinds::is_raw(&subject.name)
        }) else {
            return;
        };
        let Body::Image { path, w, h } = &subject.body else {
            return;
        };
        if *w > 0. || *h > 0. {
            return;
        }
        let Some((key, shape)) = self.raster_cache.by_path(path) else {
            return;
        };
        let generation = self.chrome_generation;
        let check = key.clone();
        let work = cx
            .background_executor()
            .spawn(async move { check.still_matches() });
        cx.spawn(async move |this, cx| {
            if work.await {
                let _ = this.update(cx, |look, cx| {
                    if look.chrome_generation == generation {
                        look.land_reopened_raster(&key, shape, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn land_reopened_raster(&mut self, key: &Key, shape: Shape, cx: &mut Context<Self>) {
        let Some(subject) = self.subject.as_mut() else {
            return;
        };
        let Body::Image { path, w, h } = &mut subject.body else {
            return;
        };
        // A header that arrived first already owns the live fit and its decode.
        if *w > 0. || *h > 0. || super::exact(path) != key.path {
            return;
        }
        let Some((image, profile)) = self.raster_cache.get(key) else {
            return;
        };
        (*w, *h) = if shape.orient >= 5 {
            (shape.h, shape.w)
        } else {
            (shape.w, shape.h)
        };
        subject.shape = shape;
        let mut quality = crate::preview_quality::Refinement::session();
        quality.ready = true;
        self.svg = Some(SvgPicture {
            path: path.clone(),
            scale: self.device_scale,
            size: key.target,
            image: Some(image),
            refusal: None,
            quality,
            interim: false,
            profile: Some(profile),
            identity: Some(key.identity),
        });
        // Paint compares the cached physical target with the live fit and scale before
        // declaring this size current. It keeps these validated pixels during a larger decode.
        self.reveal(cx);
        cx.emit(Event::PictureReady);
    }
}
