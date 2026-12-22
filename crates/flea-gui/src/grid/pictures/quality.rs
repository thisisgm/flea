//! Grid thumbnails refine only while their rows are drawn, keyed by file facts and physical size.
use super::{
    retain::{evict, pixel_budget},
    surface::{drawn_rows, Surface},
    Map, Pictures, Slot,
};
use crate::{
    grid::element::Thumbnail, preview_quality::physical, state::Shell, window::pane::PaneHost,
};
use foldhash::HashSet;
use gpui::{Context, Window};
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const QUIET: Duration = Duration::from_millis(140);

/// The device pixels along a square tile's or slot's edge: what its picture decodes to and draws 1:1.
pub(crate) fn device_edge(side: f32, scale: f32) -> u32 {
    ((side * scale).ceil() as u32).max(1)
}

/// A picture whose long edge is `edge` already holds one texel per device pixel of its tile.
pub(super) fn exact((w, h): (u32, u32), edge: u32) -> bool {
    w.max(h) == edge
}

#[derive(Default)]
pub(super) struct Motion {
    last: Option<[u32; 4]>,
    due: Option<Instant>,
    wake: Option<gpui::Task<()>>,
}

impl Motion {
    pub(super) fn deferred(&mut self, geometry: [u32; 4], moving: bool, now: Instant) -> bool {
        let old = self.last.replace(geometry);
        if moving || old.is_some_and(|old| old != geometry) {
            self.due = Some(now + QUIET);
        }
        self.moving(now)
    }

    pub(super) fn moving(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| now < due)
    }
}

pub(super) fn refine(
    pictures: &Rc<Pictures>,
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
    let grid = host
        .grid
        .as_ref()
        .filter(|_| active && allowed && !host.pane.busy());
    let wanted = grid
        .and_then(|_| drawn_rows(host, Surface::Grid))
        .map_or_else(Vec::new, |want| want.rows());
    let drawn: HashSet<_> = wanted.iter().copied().collect();
    let Some(grid) = grid else {
        map.motion = Motion::default();
        map.refinements.clear();
        if active {
            evict(map, &wanted, pixel_budget(map));
        }
        return;
    };
    let view = &grid.view;
    let now = cx.background_executor().now();
    let side = view.thumb.pixels() as f64;
    let geometry = [view.drawn_scroll(), view.size.0, view.size.1, view.scroll].map(f32::to_bits);
    if map.motion.deferred(geometry, view.glide.is_some(), now) {
        map.refinements.clear();
        if map.motion.wake.is_none() {
            let delay = map
                .motion
                .due
                .map_or(QUIET, |due| due.saturating_duration_since(now));
            let owner = cx.entity_id();
            let pictures = Rc::downgrade(pictures);
            map.motion.wake = Some(cx.spawn(async move |_, cx| {
                cx.background_executor().timer(delay).await;
                cx.update(|cx| {
                    if let Some(pictures) = pictures.upgrade() {
                        pictures.map.borrow_mut().motion.wake = None;
                        cx.notify(owner);
                    }
                });
            }));
        }
        evict(map, &wanted, pixel_budget(map));
        return;
    }
    map.refinements.retain(|row, _| drawn.contains(row));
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
            redecoding: None,
            ..
        }) = map.slots.get(&row)
        else {
            continue;
        };
        if !picture.identity.is(facts)
            || map
                .target
                .is_some_and(|edge| exact(picture.decoded(), edge))
        {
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
        // Float error may round a fitted side one pixel past the tile, which would read as oversized.
        let edge = map.target.unwrap_or(u32::MAX);
        let size = (size.0.min(edge), size.1.min(edge));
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
        if !pictures.claim_refinement(window, cx.entity_id()) {
            break;
        }
        map.bases.entry(row).or_default().made(&image, (w, h));
        let next = Arc::new(Thumbnail {
            identity: picture.identity.clone(),
            kind: picture.kind,
            image,
        });
        let old = std::mem::replace(picture, next);
        map.retire(&old);
    }
    let budget = pixel_budget(map);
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

/// A picture decoded for its tile or holding its source's own pixels draws at most 1:1 device pixels; every raster draws on a device-sized rect.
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
    let whole = decoded.0 > 0 && decoded.1 > 0;
    let fits = f64::from(decoded.0) <= f64::from(picture.width) * device
        && f64::from(decoded.1) <= f64::from(picture.height) * device;
    let tile_sized = whole && exact(decoded, device_edge(slot.width, device as f32));
    let (w, h) = if tile_sized && device.fract() == 0. {
        // A whole scale lands every edge on the device grid, so the rect needs no slack.
        let edge = |count: u32| (f64::from(count) / device) as f32;
        (edge(decoded.0), edge(decoded.1))
    } else if tile_sized || whole && own && fits {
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

#[cfg(test)]
#[test]
fn grid_refinement_waits_for_scroll_to_settle() {
    let mut motion = Motion::default();
    let now = Instant::now();
    let start = [0; 4];
    let moved = [1; 4];
    assert!(!motion.deferred(start, false, now));
    assert!(motion.deferred(moved, true, now));
    let last = now + QUIET;
    assert!(motion.deferred(moved, true, last));
    assert!(motion.deferred(moved, false, last + QUIET - Duration::from_millis(1)));
    assert!(!motion.deferred(moved, false, last + QUIET));
}
