use crate::g2::{plugins::custom_icons, quick_look_overlay};
use gpui::SvgRenderer;
use std::sync::{atomic::AtomicU64, Arc};

pub(super) fn render(
    key: &str,
    (size, scale, side): (u32, u32, u32),
    renderer: &SvgRenderer,
) -> Option<quick_look_overlay::RasterOutcome> {
    if let Some((root, asset)) = key
        .strip_prefix("\0pack\0")
        .and_then(|text| text.split_once('\0'))
    {
        return pack_asset(root.as_ref(), asset.as_ref(), side, renderer)
            .map(quick_look_overlay::RasterOutcome::Raster);
    }
    let path = custom_icons::raster_path(key, size, scale)?;
    let vector = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(flea::ui_logic_preview_core::pixels::is_vector_name);
    let outcome = quick_look_overlay::raster_run(&quick_look_overlay::RasterJob {
        raster: vector.then(|| quick_look_overlay::raster_for_path(&path, renderer.clone())),
        path,
        size: (side, side),
        epoch: 0,
        latest: Arc::new(AtomicU64::new(0)),
    });
    matches!(outcome, quick_look_overlay::RasterOutcome::Raster(_)).then_some(outcome)
}

fn pack_asset(
    root: &std::path::Path,
    asset: &std::path::Path,
    side: u32,
    renderer: &SvgRenderer,
) -> Option<Arc<gpui::RenderImage>> {
    use quick_look_overlay::{jail, raster};
    let (file, descriptor) = flea::custom_icons::open_pack_asset(root, asset)?;
    let name = asset.file_name()?.to_str()?;
    if flea::ui_logic_preview_core::pixels::is_vector_name(name) {
        let bytes = raster::read_open(file, name).ok()?;
        return raster::default_raster(renderer.clone())(&bytes, (side, side)).ok();
    }
    let outcome = jail::decode(&descriptor, (side, side), jail::Mode::First, &|| true).ok();
    drop(file);
    outcome
}
