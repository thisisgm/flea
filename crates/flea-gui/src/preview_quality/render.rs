//! Refinement uses the same codecs and sandboxes as existing previews.
use super::Request;
use crate::g2::{doc_preview::poppler, quick_look_overlay};
use gpui::RenderImage;
use std::{
    path::Path,
    sync::{atomic::Ordering, Arc},
};

pub(super) fn run(request: &Request) -> Result<Arc<RenderImage>, ()> {
    run_with(
        request,
        quick_look_overlay::jail::decode,
        super::helper::run,
    )
}

fn can_jail_decode(path: &Path, name: &str) -> bool {
    // Camera RAW containers often start with TIFF headers that image::guess_format accepts
    // but the photo worker refuses; send them straight to the external preview helper.
    !flea::rawname::is_raw_name(&flea::bytename::display(name))
        && quick_look_overlay::photo::can_sharp_decode(path)
}

fn run_with<F, H>(request: &Request, jail_decode: F, helper_run: H) -> Result<Arc<RenderImage>, ()>
where
    F: FnOnce(
        &Path,
        (u32, u32),
        quick_look_overlay::jail::Mode,
        &dyn Fn() -> bool,
    ) -> Result<Arc<RenderImage>, quick_look_overlay::RasterRefusal>,
    H: FnOnce(&Request) -> Result<Vec<u8>, ()>,
{
    let current = || request.current.load(Ordering::Acquire);
    if !current() || request.size.0 == 0 || request.size.1 == 0 {
        return Err(());
    }
    let name = request
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(())?;
    let ext = request
        .path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if flea::ui_logic_preview_core::pixels::is_host_decoded(name) {
        let job = quick_look_overlay::raster::Job {
            path: request.path.clone(),
            size: request.size,
            epoch: 1,
            latest: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            raster: None,
        };
        return match quick_look_overlay::raster::run(&job) {
            quick_look_overlay::raster::RasterOutcome::Raster(image) if current() => Ok(image),
            _ => Err(()),
        };
    }
    if ext == "pdf" {
        let doc = poppler::Document::open(&request.path).map_err(|_| ())?;
        let points = doc.page_size(0).ok_or(())?;
        let ratio = (request.size.0 as f64 / points.0).min(request.size.1 as f64 / points.1);
        let raster = doc.render(0, (points.0 * ratio).ceil() as u32).ok_or(())?;
        let pixels =
            image::RgbaImage::from_raw(raster.width, raster.height, raster.bgra).ok_or(())?;
        return Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])));
    }
    if can_jail_decode(&request.path, name) {
        if let Ok(image) = jail_decode(
            &request.path,
            request.size,
            quick_look_overlay::jail::Mode::Sharp,
            &current,
        ) {
            return Ok(image);
        }
    }
    if !current() {
        return Err(());
    }
    let bytes = helper_run(request)?;
    if !current() {
        return Err(());
    }
    decoded_thumbnail(
        &bytes,
        request.size,
        request.seed.lock().ok().and_then(|mut seed| seed.take()),
    )
}

fn decoded_thumbnail(
    bytes: &[u8],
    target: (u32, u32),
    seed: Option<Arc<RenderImage>>,
) -> Result<Arc<RenderImage>, ()> {
    use image::ImageDecoder;
    let decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ())?
        .into_decoder()
        .map_err(|_| ())?;
    let (w, h) = decoder.dimensions();
    if u64::from(w) * u64::from(h) > flea::ui_logic_preview_core::pixels::MAX_SOURCE_PIXELS {
        return Err(());
    }
    let source = image::DynamicImage::from_decoder(decoder)
        .map_err(|_| ())?
        .into_rgba8();
    let ratio = (target.0 as f64 / w as f64).min(target.1 as f64 / h as f64);
    // A video frame fills its box; any other raster keeps its own size.
    let ratio = if seed.is_some() { ratio } else { ratio.min(1.) };
    let size = (
        (w as f64 * ratio).ceil() as u32,
        (h as f64 * ratio).ceil() as u32,
    );
    let mut pixels = quick_look_overlay::photo_frames::resized_bgra(source, size);
    if let Some(seed) = seed {
        super::frame_edges::preserve(&mut pixels, &seed);
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
