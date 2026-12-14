//! Grid thumbnails refine only while their rows are drawn, keyed by file facts and physical size.
use super::{
    surface::{drawn_rows, Surface},
    Map, Slot,
};
use crate::{
    grid::element::Thumbnail, preview_quality::physical, state::Shell, window::pane::PaneHost,
};
use gpui::{Context, Window};
use std::sync::Arc;

const EDGE: u64 = flea::ui_logic_preview_core::thumbs::CACHE_SIZE as u64;

pub(super) const PIXELS: u64 = super::CAP as u64 * EDGE * EDGE;

pub(super) fn pixel_budget(map: &Map, max_tile_pixels: u64) -> u64 {
    let tile_pixels = match map.target {
        Some(edge) => u64::from(edge.max(1)).min(EDGE).pow(2),
        None => max_tile_pixels.max(EDGE * EDGE),
    };
    (map.slot_cap() as u64)
        .saturating_mul(tile_pixels)
        .min(PIXELS)
}

pub(super) fn refine(
    map: &mut Map,
    host: &PaneHost,
    active: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let allowed = map
        .policy
        .zip(map.class_for(&host.path))
        .is_some_and(|(policy, class)| !policy.cache_only(class));
    let wanted = if active && allowed {
        drawn_rows(host, Surface::Grid).map_or_else(Vec::new, |want| want.rows())
    } else {
        Vec::new()
    };
    let gone: Vec<_> = map
        .refinements
        .keys()
        .copied()
        .filter(|row| !wanted.contains(row))
        .collect();
    for row in gone {
        if let Some(mut refinement) = map.refinements.remove(&row) {
            refinement.clear(cx);
        }
    }
    let Some(side) = host
        .grid
        .as_ref()
        .map(|grid| grid.view.thumb.pixels() as f64)
        .filter(|_| active)
    else {
        return;
    };
    let mut max_tile_pixels = 0;
    for &row in &wanted {
        let Some(facts) = host.pane.held.row(row) else {
            continue;
        };
        if !map.policy.is_some_and(|policy| policy.allowed(facts)) {
            continue;
        }
        let Some(Slot::Ready {
            picture,
            capped: None,
            ..
        }) = map.slots.get(&row)
        else {
            continue;
        };
        if !picture.identity.is(facts) {
            continue;
        }
        let (w, h) = map
            .bases
            .get(&row)
            .map_or_else(|| picture.decoded(), |basis| basis.of(&picture.image));
        if w == 0 || h == 0 {
            continue;
        }
        let fit = (side / w as f64).min(side / h as f64);
        let size = physical(w as f64 * fit, h as f64 * fit, window.scale_factor().into());
        max_tile_pixels = max_tile_pixels.max(u64::from(size.0) * u64::from(size.1));
        let refinement = map.refinements.entry(row).or_default();
        let Some(Ok(image)) = refinement.poll_with_seed_lazy(
            |old| path_matches_joined(old, &host.path, &facts.name),
            || crate::navigation::history::join(&host.path, &facts.name).into(),
            size,
            (facts.size, facts.mtime),
            || (facts.icon == "video-x-generic").then(|| picture.image.clone()),
            cx,
        ) else {
            continue;
        };
        let Some(Slot::Ready { picture, .. }) = map.slots.get_mut(&row) else {
            continue;
        };
        if Arc::ptr_eq(&picture.image, &image) {
            continue;
        }
        map.bases.entry(row).or_default().made(&image, (w, h));
        let next = Arc::new(Thumbnail {
            identity: picture.identity.clone(),
            kind: picture.kind,
            image,
        });
        let old = std::mem::replace(picture, next);
        map.retire(&old);
        cx.notify();
    }
    let budget = pixel_budget(map, max_tile_pixels);
    evict(map, &wanted, budget);
}

pub(super) fn path_matches_joined(path: &std::path::Path, base: &str, name: &str) -> bool {
    let Some(text) = path.to_str() else {
        return false;
    };
    let Some(rest) = text.strip_prefix(base) else {
        return false;
    };
    if base.ends_with('/') {
        rest == name
    } else {
        rest.strip_prefix('/') == Some(name)
    }
}

/// Forgets the oldest rows no frame draws until Ready pixels fit `budget`; drawn rows always stay.
pub(super) fn evict(map: &mut Map, wanted: &[usize], budget: u64) {
    while map.retained_pixels() > budget {
        if map.evict_carried() {
            continue;
        }
        let Some(row) = map.order.iter().copied().find(|row| {
            !wanted.contains(row)
                && !map.drawn.as_ref().is_some_and(|drawn| drawn.contains(*row))
                && matches!(map.slots.get(row), Some(Slot::Ready { .. }))
        }) else {
            break;
        };
        map.forget(row);
    }
}

/// A picture holding its source's own pixels draws at most 1:1 device pixels; every raster draws on a device-sized rect.
pub(crate) fn picture_bounds(
    pictures: Option<&super::Pictures>,
    listing: usize,
    kind: Option<crate::grid::element::PictureKind>,
    slot: crate::grid::geometry::Rect,
    decoded: (u32, u32),
    window: &Window,
) -> crate::grid::geometry::Rect {
    let own = kind != Some(crate::grid::element::PictureKind::Model)
        && pictures.is_some_and(|pictures| pictures.own_pixels(listing));
    bounds(own, slot, decoded, window.scale_factor() as f64)
}

pub(super) fn bounds(
    own: bool,
    slot: crate::grid::geometry::Rect,
    decoded: (u32, u32),
    device: f64,
) -> crate::grid::geometry::Rect {
    let mut picture = crate::grid::geometry::fit_picture(slot, decoded.0, decoded.1);
    let at_own_size = own
        && decoded.0 > 0
        && decoded.1 > 0
        && f64::from(decoded.0) <= f64::from(picture.width) * device
        && f64::from(decoded.1) <= f64::from(picture.height) * device;
    let (w, h) = if at_own_size {
        crate::preview_quality::own_size(decoded, device)
    } else {
        crate::preview_quality::logical_size(picture.width as f64, picture.height as f64, device)
    };
    picture.x = slot.x + ((slot.width - w) / 2.).floor();
    picture.y = slot.y + ((slot.height - h) / 2.).floor();
    picture.width = w;
    picture.height = h;
    picture
}

pub(super) fn begin_trace(map: &mut Map, row: usize, directory: &str, name: &str) {
    if crate::bench_thumbs::enabled() {
        crate::bench_thumbs::begin(
            "thumbnail",
            &crate::navigation::history::join(directory, name),
        );
    }
    if let Some(trace) = crate::preview_trace::Trace::begin(
        "grid",
        &crate::navigation::history::join(directory, name),
    ) {
        map.traces.insert(row, trace);
    }
}
