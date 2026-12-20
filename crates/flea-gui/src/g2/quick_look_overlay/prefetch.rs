//! Prepare nearby images after the current picture has landed.
use super::{cache, jail, photo::imagesize, picture, Body, QuickLook};
use flea::ui_logic_preview_core::rect::Shape;
use gpui::{Context, Pixels, Size};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
    time::Duration,
};

// Give the active picture 30 ms to settle while keeping adjacent warm-up responsive.
pub(super) const PREFETCH_DELAY: Duration = Duration::from_millis(30);

pub(crate) fn prefetch_name(name: &str) -> bool {
    !flea::ui_logic_preview_core::kinds::is_raw(name)
        && !flea::bytename::display(name)
            .rsplit_once('.')
            .is_some_and(|(_, ext)| {
                ["gif", "webp", "apng"]
                    .iter()
                    .any(|kind| ext.eq_ignore_ascii_case(kind))
            })
}

impl QuickLook {
    pub(crate) fn cancel_prefetch(&self) {
        self.prefetch_latest.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn prefetch(
        &mut self,
        paths: Vec<PathBuf>,
        viewport: Size<Pixels>,
        device: f64,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty()
            || !self.is_open()
            || self.raster.is_some()
            || crate::bench_thumbs::enabled()
        {
            return;
        }
        let epoch = self.prefetch_latest.fetch_add(1, Ordering::SeqCst) + 1;
        let latest = self.prefetch_latest.clone();
        let keys = self.raster_cache.keys();
        let geometry = self.card_geometry(viewport, device);
        let bar = f64::from(self.scale.bar);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREFETCH_DELAY).await;
            for path in paths {
                let current_epoch = latest.clone();
                let keys = keys.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let current = || current_epoch.load(Ordering::SeqCst) == epoch;
                        if !current() {
                            return None;
                        }
                        let target = target(&path, geometry, bar, device)?;
                        let key = cache::Key::read(&path, target)?;
                        if keys.contains(&key) || !current() {
                            return None;
                        }
                        let image =
                            jail::decode(&path, target, jail::Mode::Prefetch, &current).ok()?;
                        (current() && key.still_matches()).then(|| {
                            let profile = super::backdrop::analyze(&image);
                            (key, image, profile)
                        })
                    })
                    .await;
                if latest.load(Ordering::SeqCst) != epoch {
                    break;
                }
                if let Some((key, image, profile)) = result {
                    let _ = this.update(cx, |look, cx| look.keep_raster(key, image, profile, cx));
                }
            }
        })
        .detach();
    }
}

fn target(
    path: &Path,
    geometry: super::geometry::Geometry,
    bar: f64,
    device: f64,
) -> Option<(u32, u32)> {
    let header = imagesize::header(path)?;
    let shape = Shape {
        kind: flea::ui_logic_preview_core::kinds::State::Image,
        known: true,
        w: header.width.into(),
        h: header.height.into(),
        orient: header.orientation.into(),
    };
    let (w, h) = if shape.orient >= 5 {
        (shape.h, shape.w)
    } else {
        (shape.w, shape.h)
    };
    let body = Body::Image {
        path: path.to_owned(),
        w,
        h,
    };
    let card = geometry.card(&shape);
    let room = (f64::from(card.size.width), f64::from(card.size.height));
    let (_, fit, source) = picture::fit_body(&body, room, device, bar)?;
    Some(picture::target((fit.w, fit.h), source, device, 1., false))
}
