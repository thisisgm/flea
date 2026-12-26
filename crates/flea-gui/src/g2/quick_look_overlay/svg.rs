//! The card's physical picture request and retirement of replaced atlas tiles.
use super::*;

impl SvgPicture {
    pub(super) fn profile_source(&self) -> Option<backdrop::ProfileSource> {
        Some(backdrop::ProfileSource {
            identity: self.identity?,
            profile: self.profile?,
            frames: self.image.as_ref()?.frame_count(),
        })
    }

    /// The raster as a host holds it, keyed by the device size this request asked for.
    pub(super) fn state(&self) -> RasterState {
        RasterState {
            size: Some(self.size),
            image: self.image.clone(),
            refusal: self.refusal,
        }
    }
}

impl QuickLook {
    /// The raster the card currently holds for its open vector, test support for the #336 retention check.
    #[doc(hidden)]
    pub fn svg_raster(&self) -> Option<Arc<RenderImage>> {
        self.svg.as_ref().and_then(|s| s.image.clone())
    }

    pub(super) fn full_quality(&self, cx: &gpui::App) -> bool {
        if let Some(picture) = &self.svg {
            return picture.quality.ready;
        }
        let Some(doc) = self.subject.as_ref().and_then(|subject| subject.body.doc()) else {
            return true;
        };
        use super::doc::View;
        match &doc.view {
            View::Pdf(pdf) => crate::preview_quality::pdf_ready(&pdf.read(cx).surface),
            View::Office(office) => {
                crate::preview_quality::pdf_ready(&office.read(cx).pdf.read(cx).surface)
            }
            View::Media(media) => crate::preview_quality::media_ready(media.player.read(cx)),
            _ => true,
        }
    }

    /// Borrow only first paint; its zero request size forces a fresh original-file raster at layout.
    pub(crate) fn picture_interim(
        &mut self,
        path: PathBuf,
        image: Arc<RenderImage>,
        scale: f64,
        cx: &mut Context<Self>,
    ) {
        if self.svg.is_some() || !self.subject.as_ref().is_some_and(|subject| {
            matches!(&subject.body, Body::Image { path: current, .. } if *current == path)
        }) {
            return;
        }
        let scale = if scale > 0. { scale } else { 1. };
        self.device_scale = scale;
        let profile = backdrop::analyze(&image);
        self.svg = Some(SvgPicture {
            path,
            scale,
            size: (0, 0),
            image: Some(image),
            refusal: None,
            quality: crate::preview_quality::Refinement::session(),
            interim: true,
            profile: Some(profile),
            identity: None,
        });
        self.reveal(cx);
    }

    /// The open picture at its zoomed fit times device scale, bounded by source pixels for a photo.
    pub(super) fn picture_image(
        &mut self,
        path: &Path,
        fit_w: f64,
        fit_h: f64,
        source: (f64, f64),
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> RasterState {
        use flea::ui_logic_preview_core::pixels::{is_scalable_vector_name, needs_redecode};
        let vector = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_scalable_vector_name);
        let scale = f64::from(window.scale_factor());
        // Decode at the next zoom rung to avoid requesting a new size for every gesture event.
        let step = flea::ui_logic_preview_core::keys::ZOOM_STEP;
        let rung = (self.zoom / step).ceil() * step;
        let (dw, dh) = super::picture::target((fit_w, fit_h), source, scale, rung, vector);
        if dw == 0 || dh == 0 {
            return RasterState::default();
        }
        let fresh = self.svg.as_ref().is_some_and(|s| {
            s.path == path
                && !needs_redecode(s.scale, scale)
                && (s.size == (dw, dh)
                    || (!vector && self.zoom > 1. && s.size.0 >= dw && s.size.1 >= dh))
        });
        if fresh {
            self.refine_picture(window, cx);
            return self.svg.as_ref().map(SvgPicture::state).unwrap_or_default();
        }
        if crate::bench_thumbs::enabled() {
            crate::bench_thumbs::begin("preview", &path.to_string_lossy());
        }
        // The same path keeps drawing its last raster until the new one lands; a new path retires it.
        let prior = self.svg.take();
        let keep = prior
            .as_ref()
            .filter(|s| s.path == path)
            .and_then(|s| s.image.clone());
        let interim = prior
            .as_ref()
            .is_some_and(|prior| prior.path == path && prior.interim);
        let same_path = prior.as_ref().filter(|prior| prior.path == path);
        let profile = same_path.and_then(|prior| prior.profile);
        let identity = same_path.and_then(|prior| prior.identity);
        if let Some(mut prior) = prior {
            prior.quality.clear(cx);
            if prior.path != path && prior.interim {
                self.retire_interim(prior.image, cx);
            } else if prior.path != path {
                self.retire(prior.image, cx);
            }
        }
        self.svg = Some(SvgPicture {
            path: path.to_path_buf(),
            scale,
            size: (dw, dh),
            image: keep,
            refusal: None,
            quality: crate::preview_quality::Refinement::session(),
            interim,
            profile,
            identity,
        });
        self.raster_latest.fetch_add(1, Ordering::SeqCst);
        self.raster_in_flight = false;
        self.start_raster(cx);
        self.svg.as_ref().map(SvgPicture::state).unwrap_or_default()
    }

    fn refine_picture(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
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
                .map(|id| cache::Key::new(&picture.path, size, id));
            picture.quality.ready = false;
            self.land_refinement(image, key, cx);
        }
    }

    fn start_raster(&mut self, cx: &mut Context<Self>) {
        let Some(svg) = self.svg.as_ref() else {
            return;
        };
        let job = raster::Job {
            path: svg.path.clone(),
            size: svg.size,
            epoch: self.raster_latest.load(Ordering::SeqCst),
            latest: self.raster_latest.clone(),
            raster: self.raster.clone(),
        };
        let interim = svg.interim;
        self.raster_in_flight = true;
        #[cfg(test)]
        if self.manual_raster {
            return;
        }
        if !self.raster_cache.has_target(&job.path, job.size) {
            self.decode_raster(job, interim, None, cx);
            return;
        }
        let path = job.path.clone();
        let size = job.size;
        let work = cx
            .background_executor()
            .spawn(async move { cache::Key::read(&path, size) });
        cx.spawn(async move |this, cx| {
            let key = work.await;
            let _ = this.update(cx, |ql, cx| {
                if job.latest.load(Ordering::SeqCst) != job.epoch {
                    return;
                }
                match key.as_ref().and_then(|key| ql.raster_cache.get(key)) {
                    Some((image, profile)) => {
                        ql.raster_in_flight = false;
                        ql.land_raster(image, profile, true, key, cx);
                    }
                    _ => {
                        ql.decode_raster(job, interim, key, cx);
                    }
                }
            });
        })
        .detach();
    }

    fn decode_raster(
        &mut self,
        job: raster::Job,
        interim: bool,
        key: Option<cache::Key>,
        cx: &mut Context<Self>,
    ) {
        let epoch = job.epoch;
        let prior = self.svg.as_ref().and_then(SvgPicture::profile_source);
        let work = cx.background_executor().spawn(async move {
            let identity = key.or_else(|| cache::Key::read(&job.path, job.size));
            let (landed, final_quality) = raster::decode_for_card(&job, interim);
            let identity = identity.filter(cache::Key::still_matches);
            let profile = match &landed {
                raster::RasterOutcome::Raster(image) => Some(
                    prior
                        .and_then(|prior| prior.reuse(identity.as_ref(), image))
                        .unwrap_or_else(|| backdrop::analyze(image)),
                ),
                _ => None,
            };
            (landed, profile, final_quality, identity)
        });
        cx.spawn(async move |this, cx| {
            let (landed, profile, final_quality, identity) = work.await;
            let _ = this.update(cx, |ql, cx| {
                if ql.raster_latest.load(Ordering::SeqCst) != epoch {
                    return;
                }
                ql.raster_in_flight = false;
                match (landed, profile) {
                    (raster::RasterOutcome::Raster(image), Some(profile)) => {
                        ql.land_raster(image, profile, final_quality, identity, cx)
                    }
                    (raster::RasterOutcome::Refused(refusal), _) => {
                        if let Some(svg) = ql.svg.as_mut() {
                            let interim = svg.interim.then(|| svg.image.take()).flatten();
                            if svg.interim {
                                svg.profile = None;
                            }
                            svg.interim = false;
                            if svg.image.is_none() {
                                svg.refusal = Some(refusal);
                            }
                            ql.retire_interim(interim, cx);
                        }
                        ql.clear_hidden_close_focus(cx);
                        if ql.content_ready(cx) {
                            ql.reveal(cx);
                        }
                    }
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn land_raster(
        &mut self,
        image: Arc<RenderImage>,
        profile: backdrop::ContentProfile,
        final_quality: bool,
        identity: Option<cache::Key>,
        cx: &mut Context<Self>,
    ) {
        let Some(svg) = &mut self.svg else {
            return;
        };
        svg.refusal = None;
        svg.profile = Some(profile);
        svg.identity = identity.as_ref().map(cache::Key::identity);
        svg.quality.ready = final_quality;
        let borrowed = std::mem::take(&mut svg.interim);
        let old = svg.image.replace(image.clone());
        let first = borrowed || old.is_none();
        if let Some(key) = identity.filter(|_| final_quality) {
            let shape = self.subject.as_ref().map(|subject| subject.shape);
            self.keep_raster(key, image, profile, shape, cx);
        }
        if borrowed {
            self.retire_interim(old, cx);
        } else {
            self.retire(old, cx);
        }
        if self.content_ready(cx) && (!self.revealed || !self.observations.borrow().landed()) {
            self.reveal(cx);
        }
        if first && self.subject.is_some() {
            cx.emit(Event::PictureReady);
        }
        cx.notify();
    }

    /// Puts a raster the card no longer draws on the retire list for the window that holds its tile.
    pub(super) fn retire(&mut self, image: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        if let Some(image) = image.filter(|image| {
            !self.raster_cache.contains(image)
                && !self
                    .svg
                    .as_ref()
                    .and_then(|svg| svg.image.as_ref())
                    .is_some_and(|svg| Arc::ptr_eq(svg, image))
                && !self
                    .held_raster()
                    .is_some_and(|held| Arc::ptr_eq(held, image))
                && !self
                    .retired
                    .iter()
                    .any(|retired| Arc::ptr_eq(retired, image))
        }) {
            self.retired.push(image);
        }
        self.schedule_retire(cx);
    }

    /// The column may still paint a borrowed interim, so only its last owner frees the tile.
    pub(super) fn retire_interim(
        &mut self,
        image: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) {
        self.retire(image.filter(|image| Arc::strong_count(image) == 1), cx);
    }

    /// Frees retired tiles at the end of this effect cycle, so a close frees its tile before the next frame.
    pub(super) fn schedule_retire(&mut self, cx: &mut Context<Self>) {
        if self.retired.is_empty() || self.retire_scheduled {
            return;
        }
        let Some(window) = self.window else {
            return;
        };
        self.retire_scheduled = true;
        let entity = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, app| {
                let _ = entity.update(app, |ql, _| {
                    ql.retire_scheduled = false;
                    ql.drop_retired(window);
                });
            });
        });
    }

    /// Frees every retired tile from the window's atlas.
    pub(super) fn drop_retired(&mut self, window: &mut gpui::Window) {
        for image in std::mem::take(&mut self.retired) {
            #[cfg(test)]
            self.retired_ids.push(image.id);
            let _ = window.drop_image(image);
        }
        // A lead evicted from the raster cache no longer keeps its decoded rest.
        super::jail::release_rests();
    }

    /// Retires the open vector's raster and invalidates every in-flight request for it.
    pub(super) fn retire_svg(&mut self, cx: &mut Context<Self>) {
        let (image, interim) = self.svg.take().map_or((None, false), |mut s| {
            s.quality.clear(cx);
            (s.image, s.interim)
        });
        if interim {
            self.retire_interim(image, cx);
        } else {
            self.retire(image, cx);
        }
        self.raster_latest.fetch_add(1, Ordering::SeqCst);
        self.raster_in_flight = false;
    }
}

#[cfg(test)]
#[path = "settle_tests.rs"]
mod settle_tests;

#[cfg(test)]
#[path = "atomicity_tests.rs"]
mod atomicity_tests;
