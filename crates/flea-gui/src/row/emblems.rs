//! Crisp whole-pixel theme-colored corner status badges with knockout borders, shared by List, Grid, and Columns.
use crate::g2::plugins::emblems::settings as emblem_settings;
use crate::palette::{controls::contrast_ink, Theme};
use flea::ui_logic_plugin_settings::emblems::{
    clamp_pair, pair_len, Emblem, EmblemCorner, EmblemPair,
};
use gpui::{
    fill, point, px, size, App, Bounds, Hsla, Pixels, SharedString, TransformationMatrix, Window,
};

/// Geometry parameters for one view's corner badges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// Diameter of the colored circular badge in whole logical pixels (10 or 14 px).
    pub diameter: f32,
    /// Width of the knockout halo drawn in the row ground behind the badge.
    pub knockout: f32,
    /// Slight outward corner overlap past the icon or thumbnail bounds.
    pub outset: f32,
    /// Horizontal center-to-center step between badge 0 and badge 1 along the same edge.
    pub step: f32,
    /// Whole-pixel inset from the badge circle to its centered SVG glyph box.
    pub glyph_inset: f32,
}

impl Style {
    /// Compact 10 px badge for List and Columns 16 px icon slots (8x8 glyph box).
    pub const COMPACT: Self = Self {
        diameter: 10.0,
        knockout: 1.0,
        outset: 2.0,
        step: 9.0,
        glyph_inset: 1.0,
    };

    /// 14 px badge for Grid icons and thumbnails (10x10 glyph box).
    pub const TILE: Self = Self {
        diameter: 14.0,
        knockout: 2.0,
        outset: 1.0,
        step: 17.0,
        glyph_inset: 2.0,
    };
}

macro_rules! glyph {
    ($name:literal, $body:literal) => {
        (
            SharedString::new_static(concat!("flea-emblem-r2:", $name)),
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</svg>"
            )
            .as_bytes(),
        )
    };
}

fn glyph_svg(emblem: Emblem) -> (SharedString, &'static [u8]) {
    match emblem {
        Emblem::Synced => glyph!(
            "synced",
            r#"<path d="M2.2 6.3 4.8 8.9 9.8 3.3" stroke-width="1.9"/>"#
        ),
        Emblem::Syncing => glyph!(
            "syncing",
            r#"<path d="M8.8 4.4A3.3 3.3 0 1 0 9.1 7.3" stroke-width="1.7"/><path d="M10.2 1.6v3.7H6.5Z" fill="currentColor" stroke="none"/>"#
        ),
        Emblem::Partial => glyph!(
            "partial",
            r#"<circle cx="6" cy="6" r="3.6" stroke-width="1.5"/><path d="M6 2.4v7.2A3.6 3.6 0 0 1 6 2.4Z" fill="currentColor" stroke="none"/>"#
        ),
        Emblem::Conflict => glyph!(
            "conflict",
            r#"<rect x="4.6" y="1.4" width="2.8" height="4.5" rx="1.2" fill="currentColor" stroke="none"/><circle cx="6" cy="9.4" r="1.4" fill="currentColor" stroke="none"/>"#
        ),
        Emblem::Excluded => glyph!(
            "excluded",
            r#"<rect x="2.0" y="4.7" width="8.0" height="2.6" rx="1.2" fill="currentColor" stroke="none"/>"#
        ),
        Emblem::Shared => glyph!(
            "shared",
            r#"<circle cx="6" cy="3.5" r="1.8" fill="currentColor" stroke="none"/><path d="M2.2 10.1a3.8 3.2 0 0 1 7.6 0Z" fill="currentColor" stroke="none"/>"#
        ),
        Emblem::Error => glyph!(
            "error",
            r#"<path d="M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5" stroke-width="1.7"/>"#
        ),
        Emblem::Locked => glyph!(
            "locked",
            r#"<rect x="2.6" y="5.5" width="6.8" height="4.5" rx="0.9" fill="currentColor" stroke="none"/><path d="M4.0 5.6V4.0a2.0 2.0 0 0 1 4.0 0v1.6" stroke-width="1.6"/>"#
        ),
    }
}

/// Resolve the theme-harmonized fill color for one semantic emblem.
pub fn fill_color(emblem: Emblem, theme: &Theme) -> Hsla {
    let mut ink = match emblem {
        Emblem::Synced => theme.tag_listing_inks[3],
        Emblem::Syncing => theme.tag_listing_inks[4],
        Emblem::Partial => theme.tag_listing_inks[2],
        Emblem::Conflict => theme.tag_listing_inks[1],
        Emblem::Excluded => theme.tag_listing_inks[6],
        Emblem::Shared => theme.tag_listing_inks[5],
        Emblem::Error => theme.tag_listing_inks[0],
        Emblem::Locked => theme.foreground,
    };
    ink.a = 1.0;
    ink
}

/// High-contrast glyph ink over a badge fill, picked by WCAG luminance contrast.
pub fn glyph_ink(badge_fill: Hsla) -> Hsla {
    contrast_ink(badge_fill)
}

/// Anchor bounds of badge `slot_index` (0 = primary corner, 1 = adjacent along same horizontal edge),
/// snapped to whole logical pixels so halos, circles, and glyphs stay crisp at 1x scale.
pub fn badge_bounds(
    icon_slot: Bounds<Pixels>,
    corner: EmblemCorner,
    style: Style,
    slot_index: usize,
) -> Bounds<Pixels> {
    let d = style.diameter;
    let out = style.outset;
    let left = f32::from(icon_slot.origin.x);
    let top = f32::from(icon_slot.origin.y);
    let right = f32::from(icon_slot.right());
    let bottom = f32::from(icon_slot.bottom());
    let offset = slot_index as f32 * style.step;
    let x = match corner {
        EmblemCorner::BottomRight | EmblemCorner::TopRight => right + out - d - offset,
        EmblemCorner::BottomLeft | EmblemCorner::TopLeft => left - out + offset,
    }
    .round();
    let y = match corner {
        EmblemCorner::BottomRight | EmblemCorner::BottomLeft => bottom + out - d,
        EmblemCorner::TopRight | EmblemCorner::TopLeft => top - out,
    }
    .round();
    Bounds::new(point(px(x), px(y)), size(px(d), px(d)))
}

/// Centered whole-pixel glyph box inside `bounds`.
pub fn glyph_bounds(bounds: Bounds<Pixels>, style: Style) -> Bounds<Pixels> {
    let inset = style.glyph_inset.round().max(1.0);
    let w = (f32::from(bounds.size.width) - inset * 2.0)
        .round()
        .max(4.0);
    let h = (f32::from(bounds.size.height) - inset * 2.0)
        .round()
        .max(4.0);
    Bounds::new(
        point(
            px((f32::from(bounds.origin.x) + inset).round()),
            px((f32::from(bounds.origin.y) + inset).round()),
        ),
        size(px(w), px(h)),
    )
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub struct PaintedEmblem {
    pub emblem: Emblem,
    pub corner: EmblemCorner,
    pub bounds: Bounds<Pixels>,
}

#[cfg(test)]
thread_local! {
    static RECORDED: std::cell::RefCell<Option<Vec<PaintedEmblem>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub fn start_recording() {
    RECORDED.with(|slot| *slot.borrow_mut() = Some(Vec::new()));
}

#[cfg(test)]
pub fn take_recorded() -> Vec<PaintedEmblem> {
    RECORDED.with(|slot| slot.borrow_mut().take().unwrap_or_default())
}

/// Resolve the configured physical corner into logical window coordinates so mirrored RTL
/// painting still places the badge and its stacking direction on the named physical side.
pub fn logical_corner(corner: EmblemCorner, mirrored: bool) -> EmblemCorner {
    if !mirrored {
        return corner;
    }
    match corner {
        EmblemCorner::BottomRight => EmblemCorner::BottomLeft,
        EmblemCorner::BottomLeft => EmblemCorner::BottomRight,
        EmblemCorner::TopRight => EmblemCorner::TopLeft,
        EmblemCorner::TopLeft => EmblemCorner::TopRight,
    }
}

/// Paint up to two theme-colored status badges anchored at the configured corner of `icon_slot`.
/// `ground` is the opaque row ground color used for the subtle knockout halo.
///
/// Each badge paints in its own nested `window.paint_layer` so GPUI's per-kind batching never
/// places a file icon sprite or full-color thumbnail above the badge halo or circle, and so the
/// primary badge (slot 0) always layers cleanly on top of the secondary badge (slot 1).
pub fn paint(
    pair: EmblemPair,
    icon_slot: Bounds<Pixels>,
    ground: Hsla,
    dimmed: bool,
    style: Style,
    window: &mut Window,
    cx: &mut App,
) -> usize {
    if pair[0].is_none() {
        return 0;
    }
    let (corner, max_count) = emblem_settings(cx);
    let shown = clamp_pair(pair, max_count);
    let count = pair_len(shown);
    if count == 0 {
        return 0;
    }
    let draw_corner = logical_corner(corner, window.layout_mirrored());
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    let mut knockout_color = ground;
    knockout_color.a = 1.0;
    let alpha = if dimmed { crate::list::CUT_DIM } else { 1.0 };
    // Paint secondary badge first so primary badge's knockout halo cleanly overlaps it in compact rows.
    for slot_index in (0..count).rev() {
        let Some(emblem) = shown[slot_index] else {
            continue;
        };
        let bounds = badge_bounds(icon_slot, draw_corner, style, slot_index);
        let halo = bounds.dilate(px(style.knockout));
        let halo_radius = px((style.diameter / 2.0) + style.knockout);
        let badge_fill = fill_color(emblem, &theme);
        let mut drawn_fill = badge_fill;
        drawn_fill.a = alpha;
        let mut ink = glyph_ink(badge_fill);
        ink.a = alpha;
        let glyph_box = glyph_bounds(bounds, style);
        let (key, data) = glyph_svg(emblem);
        window.paint_layer(|window| {
            window.paint_quad(fill(halo, knockout_color).corner_radii(halo_radius));
            window.paint_quad(fill(bounds, drawn_fill).corner_radii(px(style.diameter / 2.0)));
            let _ = window.paint_svg(
                glyph_box,
                key,
                Some(data),
                TransformationMatrix::unit(),
                ink,
                cx,
            );
        });
        #[cfg(test)]
        RECORDED.with(|slot| {
            if let Some(list) = slot.borrow_mut().as_mut() {
                list.push(PaintedEmblem {
                    emblem,
                    corner,
                    bounds,
                });
            }
        });
    }
    count
}

#[cfg(test)]
#[path = "emblems_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "emblems_rtl_tests.rs"]
mod rtl_tests;
