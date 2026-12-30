use super::bounds::{MAX_HEIGHT, MAX_WIDTH};
use super::*;
use crate::backend::fontinfo::specimen::tests::FONT;
use flea::ui_logic_doc_preview::font::CODE_LINES;
use harfrust::{Feature, Tag};

#[test]
fn whole_line_shaping_keeps_programming_ligatures_and_their_advances() {
    let painter = Painter::new(FONT).unwrap();
    let shaper = painter.shaping_data.shaper(&painter.shaping_font).build();
    let line = Line::plain("a -> b", 22, [255; 3]);
    let ligatures = shape(&shaper, &line.text, line.px).unwrap();

    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(line.text.as_ref());
    buffer.guess_segment_properties();
    let features = [
        Feature::new(Tag::new(b"calt"), 0, ..),
        Feature::new(Tag::new(b"liga"), 0, ..),
    ];
    let separate = shaper.shape(
        buffer,
        ShapeOptions::new().scale(Some(22 * 64)).features(&features),
    );
    let ids = |buffer: &harfrust::GlyphBuffer| {
        buffer
            .glyph_infos()
            .iter()
            .map(|glyph| glyph.glyph_id)
            .collect::<Vec<_>>()
    };
    let advance = |buffer: &harfrust::GlyphBuffer| {
        buffer
            .glyph_positions()
            .iter()
            .map(|position| position.x_advance)
            .sum::<i32>()
    };
    assert_ne!(ids(&ligatures), ids(&separate));
    assert_eq!(advance(&ligatures), advance(&separate));
}

#[test]
fn code_cells_keep_indentation_and_one_baseline_without_spilling_into_neighbors() {
    let mut painter = Painter::new(FONT).unwrap();
    let texts = ["A", "  A", "g"];
    let lines = texts.map(|text| Line::plain(text, 20, [255; 3]));
    let image = painter.draw_code(&lines, None).unwrap();
    assert_eq!(image.height as usize % CODE_LINES, 0);
    let cell_height = image.height as usize / CODE_LINES;
    assert_eq!(cell_height, 26);
    let width = image.width as usize;
    let cells: Vec<_> = image.rgba.chunks_exact(width * cell_height).collect();
    let rows = |index: usize| cells[index].chunks_exact(width);
    for index in 0..CODE_LINES {
        let mut rows = rows(index);
        assert!(rows.next().unwrap().iter().all(|pixel| pixel[3] == 0));
        assert!(rows.last().unwrap().iter().all(|pixel| pixel[3] == 0));
    }
    let left = |index| {
        rows(index)
            .filter_map(|row| row.iter().position(|pixel| pixel[3] != 0))
            .min()
            .unwrap()
    };
    let bottom = |index| {
        rows(index)
            .rposition(|row| row.iter().any(|pixel| pixel[3] != 0))
            .unwrap()
    };
    assert_eq!(left(1) - left(0), 24);
    assert_eq!(bottom(1), bottom(0));
    assert!(bottom(2) > bottom(0), "g extends below the shared baseline");
    assert_eq!(
        width,
        cells[1]
            .chunks_exact(width)
            .filter_map(|row| row.iter().rposition(|pixel| pixel[3] != 0))
            .max()
            .unwrap()
            + 2
    );
}

#[test]
fn font_r5_minimum_code_size_keeps_ink_at_fractional_density() {
    let mut painter = Painter::new(FONT).unwrap();
    let mut missing = Vec::new();
    for (scale, head, tail) in [(1.25, "$", "!"), (1.5, "!", ":")] {
        painter.density = scale;
        let tail_ink = [17; 3];
        let lines = [
            Line::plain(head, MIN_PX, [255; 3]),
            Line::plain(head, MIN_PX, [255; 3]),
            Line::plain(tail, MIN_PX, tail_ink),
        ];
        let Some(packed) = painter.draw_code(&lines, Some(MIN_PX)) else {
            missing.push(scale);
            continue;
        };
        let (tail, _, _) = painter
            .draw_at(&lines[2], MIN_PX, Surface::Code, MAX_AREA)
            .unwrap();
        let has_tail_ink = |pixel: &&[u8; 4]| pixel[3] != 0 && pixel[..3] == tail_ink;
        assert_eq!(
            packed.rgba.iter().filter(has_tail_ink).count(),
            tail.rgba.iter().filter(has_tail_ink).count(),
            "last code cell at {scale}x",
        );
    }
    assert!(missing.is_empty(), "dropped code at {missing:?}");
}

#[test]
fn mask_dimensions_and_total_pixel_area_are_bounded() {
    assert!(matches!(
        Rect::from_edges(f32::NAN, 0.0, 2.0, 2.0),
        Err(DrawError::Invalid)
    ));
    assert!(matches!(
        Rect::from_edges(0.0, 0.0, 100_000.0, 2.0),
        Err(DrawError::TooLarge)
    ));
    let too_wide = Rect::from_edges(-1.0, 0.0, MAX_WIDTH as f32, 2.0).unwrap();
    assert!(matches!(too_wide.size(MAX_AREA), Err(DrawError::TooLarge)));
    let too_many_pixels = Rect::from_edges(0.0, 0.0, MAX_WIDTH as f32, MAX_HEIGHT as f32).unwrap();
    assert!(matches!(
        too_many_pixels.size(MAX_AREA),
        Err(DrawError::TooLarge)
    ));
}

#[test]
fn bitmap_ink_uses_the_same_geometry_and_shared_allocation_budget() {
    let image = |width, height, bytes| swash::scale::image::Image {
        placement: swash::zeno::Placement {
            left: -2,
            top: 3,
            width,
            height,
        },
        content: swash::scale::image::Content::Color,
        data: vec![0; bytes],
        ..Default::default()
    };
    let mut remaining = 8;
    let mut place = |image| bitmap::place(image, 0.6, -0.6, [0; 3], &mut remaining);
    assert!(matches!(place(image(8193, 4, 0)), Err(DrawError::TooLarge)));
    assert!(matches!(place(image(2, 4, 8)), Err(DrawError::Invalid)));
    let (ink, width, GlyphPixels::Rgba(_)) = place(image(2, 4, 32)).unwrap().unwrap() else {
        panic!("expected RGBA bitmap ink");
    };
    assert_eq!(
        (ink.left, ink.top, ink.right, ink.bottom, width),
        (-1, 2, 1, -2, 2)
    );
    assert!(matches!(place(image(1, 1, 4)), Err(DrawError::TooLarge)));
    assert_eq!(remaining, 0);
}

#[test]
fn malformed_descender_is_refused_before_loading_metrics() {
    let mut broken = FONT.to_vec();
    let font = FontRef::from_index(&broken, 0).unwrap();
    let hhea = font.table(tag_from_bytes(b"hhea")).unwrap();
    let offset = hhea.as_ptr().addr() - broken.as_ptr().addr() + 6;
    broken[offset..offset + 2].copy_from_slice(&i16::MIN.to_be_bytes());
    assert!(Painter::new(&broken).is_none());
}

#[test]
fn font_r2_code_leading_scales_with_device_pixels() {
    let mut painter = Painter::new(FONT).unwrap();
    for px in [15, 20, 30, 40] {
        let lines = ["A", "  A", "g"].map(|text| Line::plain(text, px, [255; 3]));
        let image = painter.draw_code(&lines, None).unwrap();
        let cell = image.height / CODE_LINES as u32;
        assert!(
            (1.30..=1.36).contains(&(f64::from(cell) / f64::from(px))),
            "{px}px: cell {cell}"
        );
    }
}

#[test]
fn font_r2_blank_code_returns_the_skip_sentinel() {
    let mut painter = Painter::new(FONT).unwrap();
    let lines = [" ", "", "  "].map(|text| Line::plain(text, 15, [255; 3]));
    let image = painter
        .draw_code(&lines, None)
        .unwrap_or_else(Image::transparent);
    assert_eq!((image.width, image.height), (1, 1));
}
