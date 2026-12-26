//! Picture fit calculation and physical decode target sizing for Quick Look.
use super::{
    body::{fit_own, fit_painted, fit_rounded, Fit},
    Body,
};
use std::path::Path;

pub(super) fn fit_body(
    body: &Body,
    (w, h): (f64, f64),
    device: f64,
    bar: f64,
    name_bar: bool,
) -> Option<(&Path, Fit, (f64, f64))> {
    let top_bar = if name_bar { bar } else { 0. };
    let (path, sw, sh, top, bottom, painted) = match body {
        Body::Image { path, w, h } => (path, *w, *h, top_bar, 0., false),
        Body::Link { path, w, h, .. } => (path, *w, *h, bar, 0., !name_bar),
        Body::Raw { path, w, h, .. } => (path, *w, *h, top_bar, bar, false),
        _ => return None,
    };
    let room_h = h - top - bottom;
    let vector = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(flea::ui_logic_preview_core::pixels::is_scalable_vector_name);
    // A raster draws one source pixel per device pixel at most; only zoom enlarges it.
    let own = (!vector && sw >= 1. && sh >= 1.)
        .then(|| crate::preview_quality::own_size((sw as u32, sh as u32), device))
        .and_then(|(ow, oh)| fit_own(w, room_h, ow.into(), oh.into()));
    let (fit_w, fit_h) = if vector {
        (sw, sh)
    } else {
        (sw / device, sh / device)
    };
    let minimum = device.recip();
    let mut fit = match own {
        Some(own) => own,
        None if painted => fit_painted(w, room_h, fit_w, fit_h, vector, minimum)?,
        None => fit_rounded(w, room_h, fit_w, fit_h, vector, minimum)?,
    };
    fit.y += top;
    Some((path, fit, (sw, sh)))
}

pub(super) fn target(
    fit: (f64, f64),
    source: (f64, f64),
    scale: f64,
    zoom: f64,
    vector: bool,
) -> (u32, u32) {
    let size = flea::ui_logic_preview_core::pixels::decode_size(
        fit.0 * zoom,
        fit.1 * zoom,
        scale,
        source.0,
        source.1,
        vector,
    );
    crate::bench_thumbs::preview_size(source, size)
}
