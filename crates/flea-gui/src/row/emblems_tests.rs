use super::*;
use crate::palette::color;
use gpui::{canvas, AppContext, Corners, IntoElement, Render, RenderImage, Styled, TestAppContext};
use image::{Frame, RgbaImage};
use std::sync::Arc;

fn render_alpha_grid(emblem: Emblem, side: i32) -> Vec<Vec<u8>> {
    let renderer = gpui::SvgRenderer::new(Arc::new(()));
    let (key, svg) = glyph_svg(emblem);
    let parsed = renderer
        .parse_svg(svg)
        .unwrap_or_else(|e| panic!("{key}: {e}"));
    let px_side = gpui::DevicePixels(side);
    let image = renderer
        .render_parsed(
            &parsed,
            gpui::SvgSize::ExactSize(gpui::size(px_side, px_side)),
        )
        .unwrap();
    let bytes = image.as_bytes(0).unwrap();
    let n = side as usize;
    (0..n)
        .map(|y| (0..n).map(|x| bytes[(y * n + x) * 4 + 3]).collect())
        .collect()
}

#[test]
fn all_eight_emblem_svgs_parse_and_render_crisply_at_compact_and_tile_sizes() {
    let theme = Theme::default();
    for emblem in Emblem::ALL {
        let (key, _) = glyph_svg(emblem);
        for side in [8, 10] {
            let grid = render_alpha_grid(emblem, side);
            assert!(
                grid.iter().flatten().any(|&a| a >= 180),
                "{key} at {side}px rendered too faint"
            );
            assert!(
                grid.iter().flatten().any(|&a| a == 0),
                "{key} at {side}px filled entire glyph box"
            );
        }
        let fill = fill_color(emblem, &theme);
        let ink = glyph_ink(fill);
        let ratio = flea::theme::ratio(color(ink).quantized(), color(fill).quantized());
        assert!(ratio >= 4.5, "{key} glyph contrast {ratio:.2} < 4.5");
    }

    // M1 legibility invariants at both 8x8 (List/Columns) and 10x10 (Grid):
    for side in [8, 10] {
        // Conflict: at least one clear separation row between exclamation stem and dot.
        let conflict = render_alpha_grid(Emblem::Conflict, side);
        let center_x = (side as usize) / 2;
        let row_max: Vec<u8> = conflict
            .iter()
            .map(|row| row[center_x - 1..=center_x].iter().copied().max().unwrap())
            .collect();
        let has_gap = (2..row_max.len().saturating_sub(2)).any(|i| {
            row_max[i] < 64
                && row_max[..i].iter().any(|&a| a >= 180)
                && row_max[i + 1..].iter().any(|&a| a >= 180)
        });
        assert!(
            has_gap,
            "conflict at {side}px has no gap between stem and dot: {row_max:?}"
        );

        // Syncing: open hollow center so the arc does not collapse into a square smudge.
        let syncing = render_alpha_grid(Emblem::Syncing, side);
        let mid = (side as usize) / 2;
        assert!(
            syncing[mid][mid] < 64,
            "syncing at {side}px center filled in (alpha={})",
            syncing[mid][mid]
        );

        // Error: open cardinal notches so the cross does not collapse into a filled square.
        let error = render_alpha_grid(Emblem::Error, side);
        let mid = (side as usize) / 2;
        assert!(
            error[0][mid] < 64 && error[(side as usize) - 1][mid] < 64,
            "error at {side}px vertical notches filled in"
        );
        assert!(
            error[mid][0] < 64 && error[mid][(side as usize) - 1] < 64,
            "error at {side}px horizontal notches filled in"
        );

        // Shared: single silhouette person with an open neck/side margin, never a solid blob.
        let shared = render_alpha_grid(Emblem::Shared, side);
        let lit = shared.iter().flatten().filter(|&&a| a >= 128).count();
        let total = (side * side) as usize;
        assert!(
            lit * 100 / total <= 65,
            "shared at {side}px too dense ({lit}/{total})"
        );
    }
}

#[test]
fn badge_and_glyph_bounds_snap_to_whole_pixels_for_all_corners() {
    let slot = Bounds::new(point(px(20.4), px(30.6)), size(px(16.0), px(16.0)));
    for style in [Style::COMPACT, Style::TILE] {
        for corner in [
            EmblemCorner::BottomRight,
            EmblemCorner::BottomLeft,
            EmblemCorner::TopRight,
            EmblemCorner::TopLeft,
        ] {
            for slot_index in [0, 1] {
                let bounds = badge_bounds(slot, corner, style, slot_index);
                let glyph = glyph_bounds(bounds, style);
                for value in [
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                    f32::from(glyph.origin.x),
                    f32::from(glyph.origin.y),
                    f32::from(glyph.size.width),
                    f32::from(glyph.size.height),
                ] {
                    assert_eq!(value.fract(), 0.0, "non-integer coordinate {value}");
                }
            }
        }
    }

    let slot = Bounds::new(point(px(20.0), px(30.0)), size(px(16.0), px(16.0)));
    let br0 = badge_bounds(slot, EmblemCorner::BottomRight, Style::COMPACT, 0);
    let br1 = badge_bounds(slot, EmblemCorner::BottomRight, Style::COMPACT, 1);
    assert!(br1.origin.x < br0.origin.x);
    assert_eq!(br1.origin.y, br0.origin.y);

    let bl0 = badge_bounds(slot, EmblemCorner::BottomLeft, Style::COMPACT, 0);
    let bl1 = badge_bounds(slot, EmblemCorner::BottomLeft, Style::COMPACT, 1);
    assert!(bl1.origin.x > bl0.origin.x);
    assert_eq!(bl1.origin.y, bl0.origin.y);

    let tr0 = badge_bounds(slot, EmblemCorner::TopRight, Style::COMPACT, 0);
    let tl0 = badge_bounds(slot, EmblemCorner::TopLeft, Style::COMPACT, 0);
    assert!(tr0.origin.y < br0.origin.y);
    assert!(tl0.origin.y < bl0.origin.y);
    assert_eq!(tr0.origin.x, br0.origin.x);
    assert_eq!(tl0.origin.x, bl0.origin.x);
}

struct BadgeOrderHarness {
    thumbnail: Arc<RenderImage>,
}

impl Render for BadgeOrderHarness {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let thumb = self.thumbnail.clone();
        canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
                let icon_slot = Bounds::new(point(px(20.0), px(20.0)), size(px(16.0), px(16.0)));
                let thumb_slot = Bounds::new(point(px(90.0), px(20.0)), size(px(64.0), px(64.0)));
                let (folder_key, folder_svg) = crate::row::marks::Mark::Folder.svg();
                // Mirror List/Grid/Columns: icons and thumbnails paint inside one shared view layer.
                window.paint_layer(|window| {
                    // Reference quad sharing the exact layer order as the icon and thumbnail sprites.
                    window.paint_quad(fill(
                        Bounds::new(point(px(0.0), px(0.0)), size(px(220.0), px(120.0))),
                        theme.background,
                    ));
                    let _ = window.paint_svg(
                        icon_slot,
                        folder_key,
                        Some(folder_svg),
                        TransformationMatrix::unit(),
                        theme.foreground,
                        cx,
                    );
                    paint(
                        [Some(Emblem::Synced), Some(Emblem::Shared)],
                        icon_slot,
                        theme.background,
                        false,
                        Style::COMPACT,
                        window,
                        cx,
                    );
                    let _ = window.paint_image(
                        thumb_slot,
                        thumb_slot,
                        Corners::default(),
                        thumb.clone(),
                        0,
                        false,
                    );
                    paint(
                        [Some(Emblem::Locked), None],
                        thumb_slot,
                        theme.background,
                        false,
                        Style::TILE,
                        window,
                        cx,
                    );
                });
            },
        )
        .size_full()
    }
}

#[test]
fn badges_paint_strictly_above_view_layer_icons_thumbnails_and_secondary_badge() {
    let mut cx = TestAppContext::single();
    let img = RgbaImage::from_pixel(4, 4, image::Rgba([0x44, 0x88, 0xcc, 0xff]));
    let thumbnail = Arc::new(RenderImage::new(vec![Frame::new(img)]));
    let handle = cx.open_window(size(px(220.0), px(120.0)), |_, _| BadgeOrderHarness {
        thumbnail,
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        // 1 shared-layer reference quad + 3 badges x (1 halo + 1 circle) = 7 quads.
        assert_eq!(quads.len(), 7, "expected 7 quads, got {}", quads.len());
        let view_layer = quads
            .iter()
            .find(|q| q.bounds.size.width >= px(200.0).scale(scale))
            .expect("shared view layer quad");

        // Compact pair on icon_slot: secondary (left) and primary (right).
        let mut icon_halos: Vec<_> = quads
            .iter()
            .filter(|q| {
                q.bounds.origin.x > px(0.0).scale(scale)
                    && q.bounds.origin.x < px(60.0).scale(scale)
                    && q.bounds.size.width >= px(11.5).scale(scale)
            })
            .collect();
        icon_halos.sort_by(|a, b| a.bounds.origin.x.partial_cmp(&b.bounds.origin.x).unwrap());
        assert_eq!(icon_halos.len(), 2, "expected 2 compact halos");
        let (secondary_halo, primary_halo) = (icon_halos[0], icon_halos[1]);
        assert!(
            secondary_halo.order > view_layer.order,
            "secondary badge ({}) must draw strictly above shared view layer ({})",
            secondary_halo.order,
            view_layer.order
        );
        assert!(
            primary_halo.order > secondary_halo.order,
            "primary badge ({}) must draw strictly above overlapping secondary badge ({})",
            primary_halo.order,
            secondary_halo.order
        );

        // Tile badge on polychrome thumbnail.
        let tile_halo = quads
            .iter()
            .find(|q| {
                q.bounds.origin.x >= px(60.0).scale(scale)
                    && q.bounds.size.width >= px(17.5).scale(scale)
            })
            .expect("tile badge halo");
        let tile_circle = quads
            .iter()
            .find(|q| {
                q.bounds.origin.x >= px(60.0).scale(scale)
                    && q.bounds.size.width < px(17.5).scale(scale)
            })
            .expect("tile badge circle");
        assert!(
            tile_halo.order > view_layer.order,
            "tile badge ({}) must draw strictly above thumbnail view layer ({})",
            tile_halo.order,
            view_layer.order
        );
        assert_eq!(tile_circle.order, tile_halo.order);
    })
    .unwrap();
}

#[test]
fn all_bundled_themes_and_emblems_meet_wcag_4_5_contrast() {
    let doc = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let themes = doc
        .get("palettes")
        .and_then(flea::jsondoc::Json::as_object)
        .unwrap();
    let mut checked = 0usize;
    for (name, body) in themes {
        let theme = Theme::from_text(body.as_str().unwrap());
        for emblem in Emblem::ALL {
            let fill = fill_color(emblem, &theme);
            let ink = glyph_ink(fill);
            let ratio = flea::theme::ratio(color(ink).quantized(), color(fill).quantized());
            assert!(
                ratio >= 4.5,
                "{name} {} glyph contrast {ratio:.3} < 4.5",
                emblem.word()
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 184,
        "expected at least 184 theme-emblem pairs, got {checked}"
    );
}
