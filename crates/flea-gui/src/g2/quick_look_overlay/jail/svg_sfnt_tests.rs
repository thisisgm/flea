//! Unit tests for SFNT/TTC directory validation, Swash outline verification, output budget, and packed FC_INDEX handling.
#[path = "svg_sfnt_edge_tests.rs"]
mod edge_tests;
#[path = "svg_sfnt_fixtures.rs"]
mod fixtures;

pub(super) use fixtures::SyntheticFace;

use super::svg_sfnt::{
    alias_family, alias_family_checked, alias_family_with_budget, ttc_face_index,
};
use crate::presentation::bundled_font;
use fixtures::{
    build_test_name_table, format12_sub, format13_sub, format4_latin_sub, push_u32s, wrap_cmaps,
    OutlineFixture,
};

fn build_two_face_ttc(face0: &SyntheticFace, face1: &SyntheticFace) -> Vec<u8> {
    let (head, maxp, loca, glyf) = face0.core_tables();
    let (hhea, hmtx, post) = face0.metric_tables();
    let (num_tables, face0_off) = (9u16, 20usize);
    let face1_off = face0_off + 12 + usize::from(num_tables) * 16;
    let mut out = b"ttcf".to_vec();
    push_u32s(
        &mut out,
        &[0x0001_0000, 2, face0_off as u32, face1_off as u32],
    );
    out.resize(face1_off + 12 + usize::from(num_tables) * 16, 0);
    let mut append = |bytes: &[u8]| -> (u32, u32) {
        let off = out.len() as u32;
        out.extend_from_slice(bytes);
        out.resize((out.len() + 3) & !3, 0);
        (off, bytes.len() as u32)
    };
    let shared = [
        (*b"glyf", append(&glyf)),
        (*b"head", append(&head)),
        (*b"hhea", append(&hhea)),
        (*b"hmtx", append(&hmtx)),
        (*b"loca", append(&loca)),
        (*b"maxp", append(&maxp)),
        (*b"name", append(&build_test_name_table("NeutralTTC"))),
        (*b"post", append(&post)),
    ];
    for (face_off, s_cmap) in [
        (face0_off, append(&face0.cmap)),
        (face1_off, append(&face1.cmap)),
    ] {
        out[face_off..face_off + 4].copy_from_slice(&[0, 1, 0, 0]);
        out[face_off + 4..face_off + 6].copy_from_slice(&num_tables.to_be_bytes());
        for (i, (tag, (off, len))) in std::iter::once((*b"cmap", s_cmap))
            .chain(shared)
            .enumerate()
        {
            let at = face_off + 12 + i * 16;
            out[at..at + 4].copy_from_slice(&tag);
            out[at + 8..at + 12].copy_from_slice(&off.to_be_bytes());
            out[at + 12..at + 16].copy_from_slice(&len.to_be_bytes());
        }
    }
    out
}

#[test]
fn sfnt_validator_accepts_real_outlines_and_rejects_stubs_cff_headers_and_space_collision() {
    let alias_sans = |b: &[u8]| alias_family(b, 0, "IBM Plex Sans", "IBMPlexSans-Regular");

    // Positive controls: real embedded TTF and valid decodable TrueType fixtures (including PUA and empty space glyph).
    assert!(alias_sans(bundled_font::REGULAR).is_some());
    assert!(alias_sans(&SyntheticFace::valid_latin().build_ttf()).is_some());
    assert!(alias_sans(&SyntheticFace::valid_latin_with_pua().build_ttf()).is_some());

    // Negative controls: truncated 12-byte glyf stub, header-only CFF/CFF2, and space colliding with 'A'.
    assert!(
        alias_sans(&SyntheticFace::truncated_12byte_glyf().build_ttf()).is_none(),
        "truncated 12-byte glyf stub must be rejected by Swash outline decoding"
    );
    assert!(
        alias_sans(&SyntheticFace::valid_latin().build_header_only_cff(false)).is_none(),
        "header-only CFF table must be rejected"
    );
    assert!(
        alias_sans(&SyntheticFace::valid_latin().build_header_only_cff(true)).is_none(),
        "header-only CFF2 table must be rejected"
    );
    assert!(
        alias_sans(&SyntheticFace::space_collides_with_a().build_ttf()).is_none(),
        "space sharing a glyph ID with 'A' must be rejected by 63-character uniqueness"
    );

    // Partial, many-to-one, symbolic OS/2, truncated head, and empty outlines must all fail.
    assert!(alias_sans(&SyntheticFace::partial_without_m().build_ttf()).is_none());
    assert!(alias_sans(&SyntheticFace::many_to_one_format13().build_ttf()).is_none());
    assert!(alias_sans(&SyntheticFace::many_to_one_format4().build_ttf()).is_none());
    assert!(alias_sans(&SyntheticFace::symbolic_os2().build_ttf()).is_none());

    let mut stub_head = SyntheticFace::valid_latin();
    stub_head.head_len = 12;
    assert!(alias_sans(&stub_head.build_ttf()).is_none());

    let mut empty_outlines = SyntheticFace::valid_latin();
    empty_outlines.outlines = OutlineFixture::Empty;
    assert!(alias_sans(&empty_outlines.build_ttf()).is_none());
}

#[test]
fn sfnt_rejects_truncated_overlapping_duplicate_tags_and_budget_overflow() {
    let valid = SyntheticFace::valid_latin().build_ttf();
    assert!(alias_family(&valid, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_some());

    // Truncated payload offset past EOF.
    let truncated = &valid[..valid.len() - 4];
    assert!(alias_family(truncated, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Overlapping table byte spans within one face (memory amplification guard).
    let mut overlap = valid.clone();
    let glyf_off = u32::from_be_bytes(overlap[12 + 16 + 8..12 + 16 + 12].try_into().unwrap());
    overlap[12 + 32 + 8..12 + 32 + 12].copy_from_slice(&glyf_off.to_be_bytes());
    assert!(alias_family(&overlap, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Duplicate table tags within one face, keeping cmap and all required tables intact and non-overlapping.
    let dup = SyntheticFace::valid_latin().build_ttf_with_duplicate_tag();
    assert!(alias_family(&dup, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Total padded rewritten output exceeding fixed budget.
    assert!(alias_family_with_budget(
        &valid,
        0,
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular",
        valid.len() / 2
    )
    .is_none());
}

#[test]
fn ttc_extracts_packed_fc_index_checks_selected_face_and_rejects_out_of_range() {
    assert_eq!(ttc_face_index(0x0002_0000), 0);
    assert_eq!(ttc_face_index(0x0001_0001), 1);

    // Face 0 is partial (invalid), face 1 is valid Latin (sharing glyf/loca across faces).
    let ttc_0_bad_1_good = build_two_face_ttc(
        &SyntheticFace::partial_without_m(),
        &SyntheticFace::valid_latin(),
    );
    assert!(alias_family(&ttc_0_bad_1_good, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());
    assert!(alias_family(&ttc_0_bad_1_good, 1, "IBM Plex Sans", "IBMPlexSans-Regular").is_some());
    assert!(alias_family(&ttc_0_bad_1_good, 2, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Face 0 is valid Latin, face 1 is partial; packed variable-font instance 0x0002_0000 must select face 0.
    let ttc_0_good_1_bad = build_two_face_ttc(
        &SyntheticFace::valid_latin(),
        &SyntheticFace::partial_without_m(),
    );
    assert!(alias_family(
        &ttc_0_good_1_bad,
        0x0002_0000,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());
    assert!(alias_family(&ttc_0_good_1_bad, 1, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Truncated TTC offset table is rejected cleanly.
    let mut trunc_ttc = ttc_0_good_1_bad[..16].to_vec();
    trunc_ttc[8..12].copy_from_slice(&10u32.to_be_bytes());
    assert!(alias_family(&trunc_ttc, 0, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());

    // Non-TTC single font rejects non-zero face index but accepts packed instance of face 0.
    let single = SyntheticFace::valid_latin().build_ttf();
    assert!(alias_family(&single, 0x0002_0000, "IBM Plex Sans", "IBMPlexSans-Regular").is_some());
    assert!(alias_family(&single, 1, "IBM Plex Sans", "IBMPlexSans-Regular").is_none());
}

#[test]
fn sfnt_alias_family_rewrites_ttf_name_table_cleanly() {
    use gpui::{size, DevicePixels, SvgRenderer, SvgSize};
    use std::sync::Arc;

    let raw = include_bytes!("../../../../tests/fonts/JetBrainsMono-Regular.ttf");
    let aliased = alias_family(raw, 0, "IBM Plex Sans", "IBMPlexSans-Regular")
        .expect("rewrite bundled TTF name table");
    let renderer = SvgRenderer::new(Arc::new(()));
    let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="240" height="60">
      <rect width="240" height="60" fill="#000"/>
      <text x="10" y="42" font-family="IBM Plex Sans" font-size="24" fill="#fff">Flea Vector SVG</text>
    </svg>"##;
    let parsed = renderer
        .parse_svg_with_fonts(svg, [Arc::new(aliased) as gpui::SharedFontData])
        .expect("aliased TTF parses");
    let rendered = renderer
        .render_parsed(
            &parsed,
            SvgSize::ExactSize(size(DevicePixels(240), DevicePixels(60))),
        )
        .expect("aliased TTF renders");
    let bytes = rendered.as_bytes(0).expect("BGRA frame");
    let ink = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| u16::from(px[0]) + u16::from(px[1]) + u16::from(px[2]) > 180)
        .count();
    assert!(
        ink > 200,
        "aliased font rendered visible Latin ink ({ink} px)"
    );
}

#[test]
fn sfnt_cmap_selection_matches_harfrust_without_fallthrough() {
    let valid_bmp = format4_latin_sub(false);
    let bad_format13 = format13_sub(0x20, 0x7E, 1);
    let partial_format12 = format12_sub(&[(0x20, 0x20, 1), (0x78, 0x78, 2)]);
    let valid_format12 = format12_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
    ]);
    let alias_cmap = |cmap| {
        alias_family(
            &SyntheticFace {
                cmap,
                ..SyntheticFace::valid_latin()
            }
            .build_ttf(),
            0,
            "IBM Plex Sans",
            "IBMPlexSans-Regular",
        )
    };

    // HarfRust selects preferred (3, 10) or (3, 0) over (3, 1) format 4; invalid or truncated winners must reject without fallthrough.
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_bmp), (3, 10, &bad_format13)])).is_none(),
        "(3, 1) format 4 paired with (3, 10) format 13 must be rejected"
    );
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 0, &valid_bmp), (3, 1, &valid_bmp)])).is_none(),
        "(3, 1) format 4 paired with (3, 0) Windows Symbol must be rejected"
    );
    assert!(
        alias_cmap(wrap_cmaps(&[
            (3, 1, &valid_bmp),
            (3, 10, &partial_format12)
        ]))
        .is_none(),
        "(3, 1) format 4 paired with partial (3, 10) format 12 must be rejected"
    );
    // Truncated 16-byte (3, 10) format 12/13 declaring 1 group (needing 28 bytes) wins read-fonts selection and must reject.
    let trunc_format12 = &format12_sub(&[(0x20, 0x20, 1)])[..16];
    let trunc_format13 = &bad_format13[..16];
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_bmp), (3, 10, trunc_format12)])).is_none(),
        "truncated 16-byte (3, 10) format 12 must win selection and reject without falling through to (3, 1)"
    );
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_bmp), (3, 10, trunc_format13)])).is_none(),
        "truncated 16-byte (3, 10) format 13 must win selection and reject without falling through to (3, 1)"
    );
    // Truncated (3, 1) format 6 (header valid, declared entryCount exceeds subtable bytes) must win over (0, 3) and reject.
    let trunc_format6: [u8; 10] = [0, 6, 0, 10, 0, 0, 0, 0x20, 0, 95];
    assert!(
        alias_cmap(wrap_cmaps(&[(0, 3, &valid_bmp), (3, 1, &trunc_format6)])).is_none(),
        "truncated (3, 1) format 6 must win selection and reject without falling through to (0, 3)"
    );
    // Positive control: valid (3, 10) format 12 wins over (3, 1) and passes.
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_bmp), (3, 10, &valid_format12)])).is_some(),
        "valid (3, 10) format 12 must be accepted"
    );
}

fn find_sfnt_table_dir(ttf: &[u8], tag: &[u8; 4]) -> (usize, usize, usize) {
    let count = usize::from(u16::from_be_bytes([ttf[4], ttf[5]]));
    for i in 0..count {
        let rec = 12 + i * 16;
        if &ttf[rec..rec + 4] == tag {
            let off = u32::from_be_bytes(ttf[rec + 8..rec + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(ttf[rec + 12..rec + 16].try_into().unwrap()) as usize;
            return (rec, off, len);
        }
    }
    panic!("missing table {tag:?}");
}

#[test]
fn sfnt_mono_check_rejects_proportional_bad_hhea_and_short_hmtx_and_accepts_compressed() {
    let fixed = SyntheticFace::valid_latin().build_ttf();
    let proportional = SyntheticFace::proportional_latin().build_ttf();
    let compressed = SyntheticFace::compressed_fixed_latin().build_ttf();
    let gids: [u16; 63] = std::array::from_fn(|i| (i + 1) as u16);

    assert!(alias_family_checked(&fixed, 0, true, "Lilex", "Lilex-Regular").is_some());
    assert!(
        alias_family_checked(bundled_font::REGULAR, 0, true, "Lilex", "Lilex-Regular").is_some()
    );
    assert!(alias_family_checked(
        &proportional,
        0,
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());
    assert!(alias_family_checked(&proportional, 0, true, "Lilex", "Lilex-Regular").is_none());

    // Valid compressed single-advance fixed-pitch font (numberOfHMetrics == 1, hmtx len == 4 + 2*(64 - 1) == 130).
    assert_eq!(find_sfnt_table_dir(&compressed, b"hmtx").2, 130);
    assert!(flea::font_outline::all_glyphs_fixed_pitch(
        &compressed,
        0,
        &gids
    ));
    assert!(alias_family_checked(&compressed, 0, true, "Lilex", "Lilex-Regular").is_some());

    // hhea.numberOfHMetrics == 0 and > numGlyphs must return false without panicking in Swash xmtx.
    let mut zero_hmetrics = SyntheticFace::valid_latin().build_ttf();
    let (_, hhea_off, _) = find_sfnt_table_dir(&zero_hmetrics, b"hhea");
    zero_hmetrics[hhea_off + 34..hhea_off + 36].copy_from_slice(&0u16.to_be_bytes());
    assert!(!flea::font_outline::all_glyphs_fixed_pitch(
        &zero_hmetrics,
        0,
        &gids
    ));
    assert!(alias_family_checked(&zero_hmetrics, 0, true, "Lilex", "Lilex-Regular").is_none());
    zero_hmetrics[hhea_off + 34..hhea_off + 36].copy_from_slice(&65u16.to_be_bytes());
    assert!(!flea::font_outline::all_glyphs_fixed_pitch(
        &zero_hmetrics,
        0,
        &gids
    ));
    assert!(alias_family_checked(&zero_hmetrics, 0, true, "Lilex", "Lilex-Regular").is_none());

    // Shortened hmtx directory length (4 bytes while 256 payload bytes remain) must be rejected.
    let mut short_hmtx = SyntheticFace::valid_latin().build_ttf();
    let (hmtx_rec, _, orig_len) = find_sfnt_table_dir(&short_hmtx, b"hmtx");
    assert_eq!(orig_len, 256);
    short_hmtx[hmtx_rec + 12..hmtx_rec + 16].copy_from_slice(&4u32.to_be_bytes());
    assert!(!flea::font_outline::all_glyphs_fixed_pitch(
        &short_hmtx,
        0,
        &gids
    ));
    assert!(alias_family_checked(&short_hmtx, 0, true, "Lilex", "Lilex-Regular").is_none());

    // Compressed hmtx missing 2 bytes of trailing leftSideBearings (128 vs 130) must also be rejected.
    let mut short_comp = SyntheticFace::compressed_fixed_latin().build_ttf();
    let (comp_rec, _, _) = find_sfnt_table_dir(&short_comp, b"hmtx");
    short_comp[comp_rec + 12..comp_rec + 16].copy_from_slice(&128u32.to_be_bytes());
    assert!(!flea::font_outline::all_glyphs_fixed_pitch(
        &short_comp,
        0,
        &gids
    ));
    assert!(alias_family_checked(&short_comp, 0, true, "Lilex", "Lilex-Regular").is_none());
}
