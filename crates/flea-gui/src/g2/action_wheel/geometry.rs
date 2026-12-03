//! Annulus sector geometry, hit-testing, clamping, and cached PathBuilder paths.
use gpui::{point, px, Path, PathBuilder, Pixels, Point};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub const INNER: f32 = 48.64;
pub const OUTER: f32 = 119.52;
pub const BACKDROP: f32 = 125.92;
pub const GAP: f32 = 4.0;
pub const CORNER: f32 = 20.16;
pub const LABEL_INNER: f32 = 40.0;
pub const HUB_WIDTH: f32 = 92.0;
pub const HUB_HEIGHT: f32 = 42.0;
pub const BASE_FONT_SIZE: f32 = 12.0;
pub const CLAMP_MARGIN: f32 = BACKDROP + 10.0;
pub const CLOSED_SCALE: f32 = 0.78;

#[derive(Clone, Copy, Debug)]
pub struct WheelMetrics {
    pub scale: f32,
    pub inner: f32,
    pub outer: f32,
    pub backdrop: f32,
    pub gap: f32,
    pub corner: f32,
    pub label_inner: f32,
    pub clamp_margin: f32,
    pub hub_width: f32,
    pub hub_height: f32,
}

impl WheelMetrics {
    pub fn for_scale(scale: f32) -> Self {
        let s = scale.clamp(0.85, 2.0);
        Self {
            scale: s,
            inner: INNER * s,
            outer: OUTER * s,
            backdrop: BACKDROP * s,
            gap: GAP * s,
            corner: CORNER * s,
            label_inner: LABEL_INNER * s,
            clamp_margin: (BACKDROP + 10.0) * s,
            hub_width: HUB_WIDTH * s,
            hub_height: HUB_HEIGHT * s,
        }
    }
}

pub fn ui_scale_from_base(base: f32) -> f32 {
    (base / BASE_FONT_SIZE).clamp(0.85, 2.0)
}

/// Middle angle of `index` in math radians (`0` = right, `PI/2` = top, clockwise).
pub fn angle_for(index: usize, count: usize) -> f32 {
    let start = if count == 3 { PI } else { FRAC_PI_2 };
    start - TAU * (index as f32) / (count as f32)
}

pub fn point_at(radius: f32, angle: f32) -> (f32, f32) {
    (angle.cos() * radius, -angle.sin() * radius)
}

fn corner_angle(radius: f32, gap: f32) -> f32 {
    let denom = radius.max(gap * 0.5 + 0.01);
    (gap * 0.5 / denom).min(0.95).asin()
}

pub fn label_point(index: usize, count: usize) -> (f32, f32) {
    label_point_scaled(index, count, 1.0)
}

pub fn label_point_scaled(index: usize, count: usize, ui_scale: f32) -> (f32, f32) {
    let m = WheelMetrics::for_scale(ui_scale);
    let radius = m.label_inner + (m.outer - m.label_inner) * 0.56;
    point_at(radius, angle_for(index, count))
}

/// Returns the sector index under `(x, y)` relative to the wheel center, or `None`.
pub fn index_at(x: f32, y: f32, count: usize) -> Option<usize> {
    index_at_scaled(x, y, count, 1.0)
}

pub fn index_at_scaled(x: f32, y: f32, count: usize, ui_scale: f32) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let m = WheelMetrics::for_scale(ui_scale);
    let radius = x.hypot(y);
    if !(m.inner..=m.outer).contains(&radius) {
        return None;
    }
    let angle = (-y).atan2(x);
    let step = TAU / (count as f32);
    let turned = (angle_for(0, count) - angle).rem_euclid(TAU);
    let index = ((turned / step).round() as usize) % count;
    let middle = angle_for(index, count);
    let off = (angle - middle).sin().atan2((angle - middle).cos()).abs();
    let max_off = step * 0.5 - (m.gap * 0.5 / radius).min(0.95).asin();
    (off <= max_off).then_some(index)
}

pub fn clamp_center(at: Option<(f32, f32)>, width: f32, height: f32) -> (f32, f32) {
    clamp_center_scaled(at, width, height, 1.0)
}

pub fn clamp_center_scaled(
    at: Option<(f32, f32)>,
    width: f32,
    height: f32,
    ui_scale: f32,
) -> (f32, f32) {
    let margin = WheelMetrics::for_scale(ui_scale).clamp_margin;
    let (x, y) = at.unwrap_or((width * 0.5, height * 0.5));
    let cx = if width > margin * 2.0 {
        x.clamp(margin, width - margin)
    } else {
        width * 0.5
    };
    let cy = if height > margin * 2.0 {
        y.clamp(margin, height - margin)
    } else {
        height * 0.5
    };
    (cx, cy)
}

fn trace_sector(
    builder: &mut PathBuilder,
    index: usize,
    count: usize,
    cx: f32,
    cy: f32,
    scale: f32,
) {
    let inner = INNER * scale;
    let outer = OUTER * scale;
    let gap = GAP * scale;
    let corner_inset = CORNER * scale;

    let middle = angle_for(index, count);
    let step = TAU / (count as f32);
    let left = middle - step * 0.5;
    let right = middle + step * 0.5;

    let outer_left = left + corner_angle(outer, gap);
    let outer_right = right - corner_angle(outer, gap);
    let inner_left = left + corner_angle(inner, gap);
    let inner_right = right - corner_angle(inner, gap);

    let outer_fillet = ((outer_right - outer_left) * 0.24).min(0.15);
    let inner_fillet = ((inner_right - inner_left) * 0.18).min(0.18);
    let inner_wide = inner / inner_fillet.cos().max(0.01);
    let inner_edge = inner_wide + inner * inner_fillet.tan();
    let outer_inset = outer - corner_inset;

    let at = |r: f32, a: f32| -> Point<Pixels> {
        let (dx, dy) = point_at(r, a);
        point(px(cx + dx), px(cy + dy))
    };

    let outer_arc = (outer_right - outer_fillet) - (outer_left + outer_fillet) > PI;
    let inner_arc = (inner_right - inner_fillet) - (inner_left + inner_fillet) > PI;

    builder.move_to(at(inner_edge, left + corner_angle(inner_edge, gap)));
    builder.line_to(at(outer_inset, left + corner_angle(outer_inset, gap)));
    builder.curve_to(at(outer, outer_left + outer_fillet), at(outer, outer_left));
    builder.arc_to(
        point(px(outer), px(outer)),
        px(0.),
        outer_arc,
        false,
        at(outer, outer_right - outer_fillet),
    );
    builder.curve_to(
        at(outer_inset, right - corner_angle(outer_inset, gap)),
        at(outer, outer_right),
    );
    builder.line_to(at(inner_edge, right - corner_angle(inner_edge, gap)));
    builder.curve_to(
        at(inner, inner_right - inner_fillet),
        at(inner_wide, right - corner_angle(inner_wide, gap)),
    );
    builder.arc_to(
        point(px(inner), px(inner)),
        px(0.),
        inner_arc,
        true,
        at(inner, inner_left + inner_fillet),
    );
    builder.curve_to(
        at(inner_edge, left + corner_angle(inner_edge, gap)),
        at(inner_wide, left + corner_angle(inner_wide, gap)),
    );
    builder.close();
}

pub fn build_sector_paths(
    count: usize,
    cx: f32,
    cy: f32,
    scale: f32,
    stroke_width: f32,
) -> Vec<(Path<Pixels>, Path<Pixels>)> {
    (0..count)
        .filter_map(|i| {
            let mut fill = PathBuilder::fill();
            trace_sector(&mut fill, i, count, cx, cy, scale);
            let mut stroke = PathBuilder::stroke(px(stroke_width.max(1.0)));
            trace_sector(&mut stroke, i, count, cx, cy, scale);
            Some((fill.build().ok()?, stroke.build().ok()?))
        })
        .collect()
}
