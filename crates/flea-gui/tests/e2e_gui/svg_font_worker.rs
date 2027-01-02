//! Confined preview-worker integration test proving SVG Latin text avoids symbol fallback in `bwrap` + Landlock.
use super::super::svg_sandbox::require_sandbox;
use super::support::{free_sandbox, sandbox};
use flea_gui::g2::quick_look_overlay::jail::{self, Mode};
use gpui::{size, DevicePixels, RenderImage, SvgRenderer, SvgSize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const SUBJECT_TEXT: &str = "Flea Vector SVG";
const REPEATED_TEXT: &str = "AAAA AAAAAA AAA";

const SVG_GENERIC_SANS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80">
  <rect width="360" height="80" fill="#000000"/>
  <text x="16" y="56" font-family="sans-serif" font-size="36" fill="#ffffff">Flea Vector SVG</text>
</svg>"##;

const SVG_OMITTED_FAMILY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="360" height="80">
  <rect width="360" height="80" fill="#000000"/>
  <text x="16" y="56" font-size="36" fill="#ffffff">Flea Vector SVG</text>
</svg>"##;

fn replace_svg_text(svg: &str, text: &str) -> String {
    let out = svg.replacen(SUBJECT_TEXT, text, 1);
    assert_ne!(out, svg, "subject SVG must contain {SUBJECT_TEXT:?}");
    out
}

fn repeated_control_svg(svg: &str) -> String {
    let out = replace_svg_text(svg, REPEATED_TEXT);
    assert_ne!(out, svg);
    assert_eq!(out.len(), svg.len());
    out
}

fn bright_mask(image: &RenderImage) -> Vec<bool> {
    let bytes = image.as_bytes(0).expect("rendered BGRA frame");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]) > 180)
        .collect()
}

fn ink_count(mask: &[bool]) -> usize {
    mask.iter().filter(|&&b| b).count()
}

fn mask_diff_ratio(a: &[bool], b: &[bool]) -> f64 {
    assert_eq!(a.len(), b.len());
    let denom = ink_count(a).max(ink_count(b)).max(1);
    a.iter().zip(b).filter(|(x, y)| x != y).count() as f64 / denom as f64
}

fn render_with_font(svg: &str, font: &[u8]) -> Arc<RenderImage> {
    let renderer = SvgRenderer::new(Arc::new(()));
    let parsed = renderer
        .parse_svg_with_fonts(
            svg.as_bytes(),
            [Arc::new(font.to_vec()) as gpui::SharedFontData],
        )
        .expect("single-font SVG parses");
    renderer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(DevicePixels(360), DevicePixels(80))),
        )
        .expect("single-font SVG renders")
}

fn decode_confined_mask(root: &Path, name: &str, svg: &str) -> (Vec<bool>, usize) {
    let path = root.join(name);
    std::fs::write(&path, svg).unwrap_or_else(|e| panic!("{name}: write SVG fixture failed: {e}"));
    let image = jail::decode(&path, (360, 80), Mode::Vector, &|| true)
        .unwrap_or_else(|e| panic!("{name}: confined worker decode failed: {e:?}"));
    let mask = bright_mask(&image);
    let ink = ink_count(&mask);
    (mask, ink)
}

fn find_symbol_font() -> Option<Vec<u8>> {
    for candidate in [
        "/usr/share/fonts/opentype/urw-base35/StandardSymbolsPS.otf",
        "/usr/share/fonts/gsfonts/StandardSymbolsPS.otf",
        "/usr/share/fonts/URW/StandardSymbolsPS.otf",
    ] {
        let p = Path::new(candidate);
        if p.is_file() {
            return std::fs::read(p).ok();
        }
    }
    None
}

/// Minimal TrueType font where space is empty and every printable ASCII glyph shares an identical triangle outline and advance.
fn build_uniform_triangle_ttf() -> Vec<u8> {
    let num_glyphs: u16 = 96; // 0=.notdef, 1=space (0x20), 2..=95=0x21..=0x7E
    let mut tri = Vec::with_capacity(32);
    for v in [1i16, 40, 0, 540, 700, 2, 0] {
        tri.extend_from_slice(&v.to_be_bytes());
    }
    tri.extend_from_slice(&[1u8, 1, 1]);
    for v in [40i16, 250, 250, 0, 700, -700] {
        tri.extend_from_slice(&v.to_be_bytes());
    }
    tri.resize(32, 0);

    let mut glyf = Vec::with_capacity(94 * 32);
    let mut loca = Vec::with_capacity(97 * 4);
    for gid in 0..num_glyphs {
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        if gid >= 2 {
            glyf.extend_from_slice(&tri);
        }
    }
    loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());

    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    for (at, v) in [(18, 1000u16), (36, 40), (40, 540), (42, 700), (50, 1)] {
        head[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    for (at, v) in [(4, 800i16), (6, -200), (10, 600), (34, num_glyphs as i16)] {
        hhea[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }
    let mut hmtx = Vec::with_capacity(usize::from(num_glyphs) * 4);
    for _ in 0..num_glyphs {
        hmtx.extend_from_slice(&600u16.to_be_bytes());
        hmtx.extend_from_slice(&40i16.to_be_bytes());
    }

    let mut maxp = vec![0u8; 32];
    maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    for (at, v) in [(4, num_glyphs), (6, 3), (8, 1)] {
        maxp[at..at + 2].copy_from_slice(&v.to_be_bytes());
    }

    let cmap_words: [u16; 26] = [
        0,
        1,
        3,
        1,
        0,
        12,
        4,
        40,
        0,
        6,
        4,
        1,
        2,
        0x0020,
        0x007E,
        0xFFFF,
        0,
        0x0020,
        0x0021,
        0xFFFF,
        1u16.wrapping_sub(0x0020),
        2u16.wrapping_sub(0x0021),
        1,
        0,
        0,
        0,
    ];
    let cmap: Vec<u8> = cmap_words.iter().flat_map(|w| w.to_be_bytes()).collect();

    let name_entries: [(u16, &str); 4] = [
        (1, "UniformTest"),
        (2, "Regular"),
        (4, "UniformTest"),
        (6, "UniformTest"),
    ];
    let mut name = Vec::new();
    let mut name_strings = Vec::new();
    for w in [0u16, 4, (6 + 4 * 12) as u16] {
        name.extend_from_slice(&w.to_be_bytes());
    }
    for (nid, text) in name_entries {
        let start = name_strings.len() as u16;
        for u in text.encode_utf16() {
            name_strings.extend_from_slice(&u.to_be_bytes());
        }
        let len = (name_strings.len() as u16) - start;
        for w in [3u16, 1, 0x0409, nid, len, start] {
            name.extend_from_slice(&w.to_be_bytes());
        }
    }
    name.extend_from_slice(&name_strings);

    let mut post = vec![0u8; 32];
    post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&3u16.to_be_bytes());
    os2[4..6].copy_from_slice(&400u16.to_be_bytes());
    os2[6..8].copy_from_slice(&5u16.to_be_bytes());
    os2[68..70].copy_from_slice(&800i16.to_be_bytes());
    os2[70..72].copy_from_slice(&(-200i16).to_be_bytes());
    os2[74..76].copy_from_slice(&800u16.to_be_bytes());
    os2[76..78].copy_from_slice(&200u16.to_be_bytes());
    os2[78..82].copy_from_slice(&1u32.to_be_bytes());

    let tables: [([u8; 4], Vec<u8>); 10] = [
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    let mut out = vec![0u8, 1, 0, 0, 0, 10, 0, 128, 0, 3, 0, 32];
    out.resize(12 + tables.len() * 16, 0);
    for (i, (tag, data)) in tables.iter().enumerate() {
        let off = out.len() as u32;
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        let rec = &mut out[12 + i * 16..12 + (i + 1) * 16];
        rec[0..4].copy_from_slice(tag);
        rec[8..12].copy_from_slice(&off.to_be_bytes());
        rec[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
    out
}

#[test]
fn confined_preview_worker_renders_latin_svg_without_symbol_fallback() {
    if !require_sandbox() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let root = sandbox("svg-latin-worker");
    let symbol_bytes = find_symbol_font();
    for (stem, svg) in [
        ("generic-sans", SVG_GENERIC_SANS),
        ("omitted-family", SVG_OMITTED_FAMILY),
    ] {
        let name = format!("{stem}.svg");
        let (mask, ink) = decode_confined_mask(&root, &name, svg);
        assert!(
            ink > 400,
            "{name}: expected visible Latin ink from worker, got {ink}"
        );
        let repeated_svg = repeated_control_svg(svg);
        let (repeated_mask, repeated_ink) =
            decode_confined_mask(&root, &format!("{stem}-repeated.svg"), &repeated_svg);
        assert!(
            repeated_ink > 400,
            "{name}: expected visible repeated-control ink from worker, got {repeated_ink}"
        );
        let distinct_ratio = mask_diff_ratio(&mask, &repeated_mask);
        assert!(
            distinct_ratio > 0.25,
            "{name}: confined worker did not render distinct Latin glyphs (diff {distinct_ratio:.3})"
        );
        let (a_mask, a_ink) =
            decode_confined_mask(&root, &format!("{stem}-a.svg"), &replace_svg_text(svg, "A"));
        let (v_mask, v_ink) =
            decode_confined_mask(&root, &format!("{stem}-v.svg"), &replace_svg_text(svg, "V"));
        assert!(a_ink > 60, "{name}: expected visible 'A' ink, got {a_ink}");
        assert!(v_ink > 60, "{name}: expected visible 'V' ink, got {v_ink}");
        let shape_ratio = mask_diff_ratio(&a_mask, &v_mask);
        assert!(
            shape_ratio > 0.25,
            "{name}: confined worker did not separate 'A' and 'V' shapes (diff {shape_ratio:.3})"
        );
        eprintln!(
            "svg_font_worker confined {name}: ink={ink} repeated_ink={repeated_ink} repeated_diff={distinct_ratio:.3} a_ink={a_ink} v_ink={v_ink} av_diff={shape_ratio:.3}"
        );
        if let Some(sym) = symbol_bytes.as_ref() {
            let sym_mask = bright_mask(&render_with_font(svg, sym));
            let ratio = mask_diff_ratio(&mask, &sym_mask);
            assert!(
                ratio > 0.25,
                "{name}: confined worker matched Standard Symbols PS (diff {ratio:.3})"
            );
        }
    }
    free_sandbox(&root);
}

#[test]
fn identical_glyph_shapes_fail_distinct_glyph_comparison() {
    let ttf = build_uniform_triangle_ttf();
    for (name, svg) in [
        ("generic-sans.svg", SVG_GENERIC_SANS),
        ("omitted-family.svg", SVG_OMITTED_FAMILY),
    ] {
        let mask = bright_mask(&render_with_font(svg, &ttf));
        let repeated_mask = bright_mask(&render_with_font(&repeated_control_svg(svg), &ttf));
        let ink = ink_count(&mask);
        let repeated_ink = ink_count(&repeated_mask);
        assert!(ink > 400, "{name}: uniform-shape font ink too low ({ink})");
        assert!(
            repeated_ink > 400,
            "{name}: uniform-shape repeated ink too low ({repeated_ink})"
        );
        let rep_ratio = mask_diff_ratio(&mask, &repeated_mask);
        assert_eq!(mask, repeated_mask, "{name}: masks must be identical");
        assert_eq!(
            rep_ratio.to_bits(),
            0.0_f64.to_bits(),
            "{name}: expected 0.0 diff for uniform-shape font, got {rep_ratio:.6}"
        );
        assert!(rep_ratio <= 0.25);

        let a_mask = bright_mask(&render_with_font(&replace_svg_text(svg, "A"), &ttf));
        let v_mask = bright_mask(&render_with_font(&replace_svg_text(svg, "V"), &ttf));
        assert!(ink_count(&a_mask) > 60, "{name}: uniform 'A' ink too low");
        assert!(ink_count(&v_mask) > 60, "{name}: uniform 'V' ink too low");
        let av_ratio = mask_diff_ratio(&a_mask, &v_mask);
        assert_eq!(
            a_mask, v_mask,
            "{name}: 'A' and 'V' masks must be identical"
        );
        assert_eq!(
            av_ratio.to_bits(),
            0.0_f64.to_bits(),
            "{name}: expected 0.0 'A'/'V' diff for uniform-shape font, got {av_ratio:.6}"
        );
        assert!(av_ratio <= 0.25);
        eprintln!(
            "svg_font_worker negative-control {name}: ink={ink} repeated_ink={repeated_ink} repeated_diff={rep_ratio:.3} a_ink={} v_ink={} av_diff={av_ratio:.3}",
            ink_count(&a_mask),
            ink_count(&v_mask),
        );
    }
}
