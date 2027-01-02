//! Decode a plugin's candidate PNG without replacing the displayed subject or raster.
use super::*;
use gpui::{Task, Window};

pub(crate) struct StagedPicture {
    path: PathBuf,
    size: (u32, u32),
    scale: f64,
    image: Arc<RenderImage>,
    profile: backdrop::ContentProfile,
    identity: Option<cache::Key>,
    final_quality: bool,
}

#[cfg(test)]
pub(super) type ManualDecode = async_channel::Sender<Result<Arc<RenderImage>, RasterRefusal>>;

impl QuickLook {
    pub(crate) fn stage_plugin_picture(
        &mut self,
        path: PathBuf,
        source: (f64, f64),
        page: &PluginPage,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<StagedPicture, RasterRefusal>> {
        let scale = f64::from(window.scale_factor());
        let (w, h) = source;
        let shape = Shape {
            kind: State::Image,
            known: true,
            w,
            h,
            orient: 1,
        };
        let body = Body::Image {
            path: path.clone(),
            w,
            h,
        };
        let mut geometry = self.card_geometry(window.viewport_size(), scale);
        let has_pager = page.has_pager();
        if has_pager {
            geometry = geometry.with_plugin_bar(page.bar_min(&self.i18n, self.scale, window));
        }
        let card = geometry.card_for(&shape, Some(&body), false, false);
        let has_bar = has_pager || self.name_bar.is_shown();
        let inset = if has_bar && !geometry.expanded {
            2. * geometry::BORDER
        } else {
            0.
        };
        let Some((_, fit, _)) = picture::fit_body(
            &body,
            (
                (f64::from(card.size.width) - inset).max(1.),
                (f64::from(card.size.height) - inset).max(1.),
            ),
            scale,
            f64::from(look::bar_height(self.scale)),
            has_bar,
        ) else {
            return Task::ready(Err(RasterRefusal::Unreadable));
        };
        let size = picture::target((fit.w, fit.h), source, scale, 1., false);
        let pinned = page.picture.clone();
        let job = raster::Job {
            path: path.clone(),
            size,
            epoch: 0,
            latest: Default::default(),
            raster: self.raster.clone(),
        };
        #[cfg(test)]
        if self.manual_raster {
            let (sender, receiver) = async_channel::bounded(1);
            self.plugin_decode = Some(sender);
            return cx.background_executor().spawn(async move {
                let image = receiver
                    .recv()
                    .await
                    .map_err(|_| RasterRefusal::Unreadable)??;
                let profile = backdrop::analyze(&image);
                Ok(StagedPicture {
                    path,
                    size,
                    scale,
                    image,
                    profile,
                    identity: None,
                    final_quality: true,
                })
            });
        }
        cx.background_executor().spawn(async move {
            let identity = cache::Key::read(&path, size);
            let (outcome, final_quality) = raster::decode_for_card(&job, false);
            let identity = identity.filter(cache::Key::still_matches);
            drop(pinned);
            let image = match outcome {
                raster::RasterOutcome::Raster(image) => image,
                raster::RasterOutcome::Refused(refusal) => return Err(refusal),
                raster::RasterOutcome::Superseded => return Err(RasterRefusal::Unreadable),
            };
            let profile = backdrop::analyze(&image);
            Ok(StagedPicture {
                path,
                size,
                scale,
                image,
                profile,
                identity,
                final_quality,
            })
        })
    }

    pub(crate) fn install_plugin_picture(
        &mut self,
        picture: StagedPicture,
        cx: &mut Context<Self>,
    ) {
        let StagedPicture {
            path,
            size,
            scale,
            image,
            profile,
            identity,
            final_quality,
        } = picture;
        self.device_scale = scale;
        self.svg = Some(SvgPicture {
            path,
            scale,
            size,
            image: None,
            refusal: None,
            quality: crate::preview_quality::Refinement::session(),
            interim: false,
            profile: None,
            identity: None,
        });
        self.land_raster(image, profile, final_quality, identity, cx);
    }

    #[cfg(test)]
    pub(crate) fn hold_plugin_raster(&mut self) {
        self.manual_raster = true;
    }

    #[cfg(test)]
    pub(crate) fn deliver_plugin_raster(
        &mut self,
        result: Result<Arc<RenderImage>, RasterRefusal>,
    ) {
        self.plugin_decode
            .take()
            .expect("staged plugin PNG")
            .try_send(result)
            .unwrap();
    }
}
