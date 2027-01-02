//! Unit tests for SFNT/TTC directory validation, Swash outline verification, output budget, and packed FC_INDEX handling.
#[path = "svg_sfnt_fixtures.rs"]
mod fixtures;

pub(super) use fixtures::SyntheticFace;

use super::svg_sfnt::{alias_family, alias_family_with_budget, ttc_face_index};
use crate::presentation::bundled_font;
use fixtures::{build_two_face_ttc, OutlineFixture};

#[test]
fn sfnt_validator_accepts_real_outlines_and_rejects_stubs_cff_headers_and_space_collision() {
    // Positive controls: real embedded TTF and valid decodable TrueType fixtures (including PUA and empty space glyph).
    assert!(alias_family(
        bundled_font::REGULAR,
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());
    assert!(alias_family(
        &SyntheticFace::valid_latin().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());
    assert!(alias_family(
        &SyntheticFace::valid_latin_with_pua().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());

    // Negative controls: truncated 12-byte glyf stub, header-only CFF/CFF2, and space colliding with 'A'.
    assert!(
        alias_family(
            &SyntheticFace::truncated_12byte_glyf().build_ttf(),
            0,
            "IBM Plex Sans",
            "IBMPlexSans-Regular"
        )
        .is_none(),
        "truncated 12-byte glyf stub must be rejected by Swash outline decoding"
    );
    assert!(
        alias_family(
            &SyntheticFace::valid_latin().build_header_only_cff(false),
            0,
            "IBM Plex Sans",
            "IBMPlexSans-Regular"
        )
        .is_none(),
        "header-only CFF table must be rejected"
    );
    assert!(
        alias_family(
            &SyntheticFace::valid_latin().build_header_only_cff(true),
            0,
            "IBM Plex Sans",
            "IBMPlexSans-Regular"
        )
        .is_none(),
        "header-only CFF2 table must be rejected"
    );
    assert!(
        alias_family(
            &SyntheticFace::space_collides_with_a().build_ttf(),
            0,
            "IBM Plex Sans",
            "IBMPlexSans-Regular"
        )
        .is_none(),
        "space sharing a glyph ID with 'A' must be rejected by 63-character uniqueness"
    );

    // Partial, many-to-one, symbolic OS/2, truncated head, and empty outlines must all fail.
    assert!(alias_family(
        &SyntheticFace::partial_without_m().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());
    assert!(alias_family(
        &SyntheticFace::many_to_one_format13().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());
    assert!(alias_family(
        &SyntheticFace::many_to_one_format4().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());
    assert!(alias_family(
        &SyntheticFace::symbolic_os2().build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());

    let mut stub_head = SyntheticFace::valid_latin();
    stub_head.head_len = 12;
    assert!(alias_family(
        &stub_head.build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());

    let mut empty_outlines = SyntheticFace::valid_latin();
    empty_outlines.outlines = OutlineFixture::Empty;
    assert!(alias_family(
        &empty_outlines.build_ttf(),
        0,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_none());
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
