mod analyze;
mod matte;
mod paint;
#[cfg(test)]
mod sampling_tests;
#[cfg(test)]
mod tests;

pub(super) use analyze::{analyze, ContentProfile};
pub(super) use paint::under;

use super::{cache::Key, look::Look, photo_source::Identity, QuickLook, SvgPicture};
use gpui::{Context, Div, RenderImage};
use matte::ThemeMattes;
use std::{
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum BackdropMode {
    #[default]
    Auto,
    Theme,
    Light,
    Dark,
    Checker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedBackdrop {
    Theme,
    Light,
    Dark,
    Checker,
}

#[derive(Default)]
pub(super) struct State {
    mode: BackdropMode,
    pill_task: Option<gpui::Task<()>>,
}

impl State {
    pub(super) fn cancel_pill(&mut self) {
        self.pill_task = None;
    }

    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

impl BackdropMode {
    fn next(self) -> Self {
        match self {
            Self::Auto => Self::Theme,
            Self::Theme => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::Checker,
            Self::Checker => Self::Auto,
        }
    }
}

pub(super) struct Backdrop {
    resolved: ResolvedBackdrop,
    mattes: Option<ThemeMattes>,
}

pub(super) struct ProfileSource {
    pub(super) identity: Identity,
    pub(super) profile: ContentProfile,
    pub(super) frames: usize,
}

impl ProfileSource {
    pub(super) fn reuse(self, key: Option<&Key>, image: &RenderImage) -> Option<ContentProfile> {
        if key?.identity() != self.identity {
            return None;
        }
        // A streamed blank lead never had a chance to probe the middle and last frames.
        if self.frames == 1 && self.profile.empty_fg && image.frame_count() > 1 {
            return None;
        }
        Some(self.profile)
    }
}

impl QuickLook {
    pub(super) fn profile_interim(&self, image: Arc<RenderImage>, cx: &mut Context<Self>) {
        let id = image.id;
        let work = cx
            .background_executor()
            .spawn(async move { analyze(&image) });
        cx.spawn(async move |this, cx| {
            let profile = work.await;
            let _ = this.update(cx, |look, cx| {
                let pictures = look
                    .svg
                    .iter_mut()
                    .chain(look.held.iter_mut().filter_map(|held| held.svg.as_mut()));
                for svg in pictures {
                    if svg.interim && svg.image.as_ref().is_some_and(|image| image.id == id) {
                        svg.profile = Some(profile);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn land_refinement(
        &mut self,
        image: Arc<RenderImage>,
        key: Option<Key>,
        cx: &mut Context<Self>,
    ) {
        if let Some(profile) = self
            .svg
            .as_ref()
            .and_then(SvgPicture::profile_source)
            .and_then(|source| source.reuse(key.as_ref(), &image))
        {
            self.land_raster(image, profile, true, key, cx);
            return;
        }
        let epoch = self.raster_latest.load(Ordering::SeqCst);
        self.raster_in_flight = true;
        let work = cx.background_executor().spawn(async move {
            let profile = analyze(&image);
            (image, profile)
        });
        cx.spawn(async move |this, cx| {
            let (image, profile) = work.await;
            let _ = this.update(cx, |look, cx| {
                if look.raster_latest.load(Ordering::SeqCst) == epoch {
                    look.raster_in_flight = false;
                    look.land_raster(image, profile, true, key, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn cycle_backdrop(&mut self, cx: &mut Context<Self>) {
        self.backdrop.mode = self.backdrop.mode.next();
        let timer = cx.background_executor().timer(Duration::from_millis(1400));
        self.backdrop.pill_task = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |look, cx| {
                look.backdrop.cancel_pill();
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn picture_backdrop(&self, look: &Look) -> Backdrop {
        let mut mattes = None;
        let mut colors =
            || *mattes.get_or_insert_with(|| ThemeMattes::from_background(look.background));
        use BackdropMode::*;
        let resolved = match self.backdrop.mode {
            Auto => self
                .svg
                .as_ref()
                .and_then(|svg| svg.profile)
                .filter(|profile| !profile.opaque)
                .map_or(ResolvedBackdrop::Theme, |profile| {
                    matte::resolve_auto(&profile, look.background, colors())
                }),
            Theme => ResolvedBackdrop::Theme,
            Light => ResolvedBackdrop::Light,
            Dark => ResolvedBackdrop::Dark,
            Checker => ResolvedBackdrop::Checker,
        };
        if resolved != ResolvedBackdrop::Theme {
            colors();
        }
        Backdrop { resolved, mattes }
    }

    pub(super) fn backdrop_pill(
        &self,
        backdrop: &Backdrop,
        bottom: f32,
        look: &Look,
    ) -> Option<Div> {
        self.backdrop.pill_task.as_ref()?;
        let label = match self.backdrop.mode {
            BackdropMode::Auto => self.i18n.tr("preview.backdrop.auto"),
            BackdropMode::Theme => self.i18n.tr("preview.backdrop.theme"),
            BackdropMode::Light => self.i18n.tr("preview.backdrop.light"),
            BackdropMode::Dark => self.i18n.tr("preview.backdrop.dark"),
            BackdropMode::Checker => self.i18n.tr("preview.backdrop.checker"),
        };
        Some(paint::pill(
            backdrop,
            bottom,
            look,
            self.scale.caption,
            &label,
        ))
    }
}

#[cfg(test)]
impl QuickLook {
    pub(crate) fn backdrop_mode(&self) -> BackdropMode {
        self.backdrop.mode
    }

    pub(crate) fn resolved_backdrop_for_test(&self, look: &Look) -> ResolvedBackdrop {
        self.picture_backdrop(look).resolved
    }
}
