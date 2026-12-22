//! Prepare nearby images after the current picture has landed.
use super::{cache, jail, photo::imagesize, picture, Body, QuickLook};
use flea::ui_logic_preview_core::rect::Shape;
use gpui::{Context, Pixels, Size};
use std::{
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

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
    #[cfg(test)]
    pub(crate) fn prefetch_epoch(&self) -> u64 {
        self.prefetch_latest.load(Ordering::SeqCst)
    }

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
        let bar = f64::from(super::look::bar_height(self.scale));
        cx.spawn(async move |this, cx| {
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
                        let vector = path
                            .to_str()
                            .is_some_and(flea::ui_logic_preview_core::pixels::is_vector_name);
                        let (target, shape) = target(&path, geometry, bar, device, vector)?;
                        let mode = if vector {
                            jail::Mode::host(&path)
                        } else {
                            jail::Mode::Prefetch
                        };
                        let key = cache::Key::read(&path, target)?;
                        if keys.contains(&key) || !current() {
                            return None;
                        }
                        let image = jail::decode(&path, target, mode, &current).ok()?;
                        (current() && key.still_matches()).then(|| {
                            let profile = super::backdrop::analyze(&image);
                            (key, image, profile, shape)
                        })
                    })
                    .await;
                if latest.load(Ordering::SeqCst) != epoch {
                    break;
                }
                if let Some((key, image, profile, shape)) = result {
                    let _ = this.update(cx, |look, cx| {
                        look.keep_raster(key, image, profile, Some(shape), cx)
                    });
                }
            }
        })
        .detach();
    }
}

fn svg_header(path: &Path) -> Option<imagesize::Header> {
    use std::io::Read;
    const PROBE: u64 = 65_536;
    let raw = flea::imagesvg::read_probe(path, flea::ui_logic_preview_core::pixels::MAX_SVG_BYTES)?;
    let bytes = if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(raw.as_slice())
            .take(PROBE)
            .read_to_end(&mut out)
            .ok()?;
        out
    } else {
        raw
    };
    let (width, height, orientation) = flea::imagesvg::svg(&bytes)?;
    (width > 0 && height > 0).then_some(imagesize::Header {
        width,
        height,
        orientation,
    })
}

fn target(
    path: &Path,
    geometry: super::geometry::Geometry,
    bar: f64,
    device: f64,
    vector: bool,
) -> Option<((u32, u32), Shape)> {
    let header = if vector {
        svg_header(path)?
    } else {
        imagesize::header(path)?
    };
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
    Some((
        picture::target((fit.w, fit.h), source, device, 1., vector),
        shape,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};
    use std::sync::Arc;

    #[test]
    fn vector_prefetch_preserves_intrinsic_aspect_ratio_instead_of_square_512() {
        let svg =
            std::env::temp_dir().join(format!("flea-svg-prefetch-{}.svg", std::process::id()));
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200" viewBox="0 0 800 200"></svg>"#,
        )
        .unwrap();
        let look = QuickLook::new(Arc::new(crate::test_catalogs::english()));
        let geometry = look.card_geometry(size(px(1200.), px(800.)), 1.);
        let result = target(&svg, geometry, f64::from(look.scale.bar), 1., true);
        let _ = std::fs::remove_file(&svg);
        let ((tw, th), shape) = result.expect("svg target");
        assert!(shape.known);
        assert_eq!((shape.w, shape.h), (800., 200.));
        assert!(tw > th * 3 && tw != th, "proportional target: {tw}x{th}");
    }
}
