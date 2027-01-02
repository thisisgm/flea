//! Edge regression tests for SFNT `DMAP` rejection and strict Format 4 / Format 12 `cmap` parity with `read-fonts 0.47.0`.
use super::super::svg_sfnt::{alias_family, alias_family_checked};
use super::fixtures::{
    format12_sub, format4_segments_sub, pack_sfnt, push_u16s, wrap_cmaps, SyntheticFace,
};

fn alias_cmap(cmap: Vec<u8>) -> Option<Vec<u8>> {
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
}

/// Builds a 5-segment Format 4 subtable whose `'A'..='Z'` segment (index 2, `rem_segs = 3`) uses
/// caller-controlled `idRangeOffset`, `idDelta`, and `glyphIdArray` payload.
fn format4_indirect_upper_sub(range_offset: u16, upper_delta: u16, glyphs: &[u16]) -> Vec<u8> {
    let seg_count = 5u16;
    let seg_x2 = seg_count * 2;
    let total = (16 + usize::from(seg_x2) * 4 + glyphs.len() * 2) as u16;
    let mut sub = Vec::with_capacity(usize::from(total));
    push_u16s(&mut sub, &[4, total, 0, seg_x2, 8, 2, 2]);
    // endCode[5], reservedPad, startCode[5], idDelta[5], idRangeOffset[5]
    push_u16s(&mut sub, &[0x20, 0x39, 0x5A, 0x7A, 0xFFFF, 0]);
    push_u16s(&mut sub, &[0x20, 0x30, 0x41, 0x61, 0xFFFF]);
    push_u16s(
        &mut sub,
        &[
            1u16.wrapping_sub(0x20),
            2u16.wrapping_sub(0x30),
            upper_delta,
            38u16.wrapping_sub(0x61),
            1,
        ],
    );
    push_u16s(&mut sub, &[0, 0, range_offset, 0, 0]);
    push_u16s(&mut sub, glyphs);
    sub
}

#[test]
fn sfnt_rejects_dmap_override_for_sans_and_mono() {
    let face = SyntheticFace::valid_latin();
    let without_dmap = face.build_ttf();
    assert!(alias_family_checked(
        &without_dmap,
        0,
        false,
        "IBM Plex Sans",
        "IBMPlexSans-Regular"
    )
    .is_some());
    assert!(alias_family_checked(&without_dmap, 0, true, "Lilex", "Lilex-Regular").is_some());

    // Valid DMAP table overriding 'A' (codepoint 65 / 0x41) to glyph 1.
    let dmap_sub = format4_segments_sub(&[(0x41, 0x41, 1)]);
    let dmap = wrap_cmaps(&[(3, 1, &dmap_sub)]);
    let mut tables = face.ttf_tables();
    tables.push((*b"DMAP", dmap));
    let with_dmap = pack_sfnt([0, 1, 0, 0], &tables);

    assert!(
        alias_family_checked(&with_dmap, 0, false, "IBM Plex Sans", "IBMPlexSans-Regular")
            .is_none(),
        "candidate with DMAP table must be rejected for sans-serif"
    );
    assert!(
        alias_family_checked(&with_dmap, 0, true, "Lilex", "Lilex-Regular").is_none(),
        "candidate with DMAP table must be rejected for monospace"
    );
}

#[test]
fn sfnt_format4_rejects_overlapping_unsorted_and_inverted_segments() {
    let ordered = format4_segments_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
    ]);
    assert!(alias_cmap(wrap_cmaps(&[(3, 1, &ordered)])).is_some());

    // Duplicate/overlapping (0x41, 0x5A, 1) immediately after (0x41, 0x5A, 12).
    let dup_overlap = format4_segments_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x41, 0x5A, 1),
        (0x61, 0x7A, 38),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &dup_overlap)])).is_none(),
        "overlapping/duplicate Format 4 segment must be rejected"
    );

    // Partially overlapping segment (0x50..=0x5F) after (0x41..=0x5A).
    let partial_overlap = format4_segments_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x50, 0x5F, 12),
        (0x61, 0x7A, 38),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &partial_overlap)])).is_none(),
        "partially overlapping Format 4 segment must be rejected"
    );

    // Unsorted segments: 'a'..='z' before 'A'..='Z'.
    let unsorted = format4_segments_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x61, 0x7A, 38),
        (0x41, 0x5A, 12),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &unsorted)])).is_none(),
        "unsorted Format 4 segments must be rejected"
    );

    // Inverted non-Latin segment (start > end) after valid Latin segments.
    let inverted = format4_segments_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
        (0x85, 0x80, 1),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &inverted)])).is_none(),
        "Format 4 segment with start > end must be rejected"
    );
}

#[test]
fn sfnt_format4_validates_indirect_glyph_id_array_and_rejects_bad_range_offsets() {
    let direct_gids: Vec<u16> = (12..=37).collect();
    let shifted_gids: Vec<u16> = (10..=35).collect();

    // Positive controls: valid indirect glyphIdArray mapping (range_offset = 2 * rem_segs = 6) with zero and non-zero idDelta.
    let valid_zero_delta = format4_indirect_upper_sub(6, 0, &direct_gids);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_zero_delta)])).is_some(),
        "valid indirect Format 4 mapping with idDelta=0 must be accepted"
    );
    let valid_with_delta = format4_indirect_upper_sub(6, 2, &shifted_gids);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &valid_with_delta)])).is_some(),
        "valid indirect Format 4 mapping with non-zero idDelta must be accepted"
    );

    // Raw 0 entry in glyphIdArray must NOT receive idDelta and must be rejected as missing glyph.
    let mut zero_entry: Vec<u16> = (10..=35).collect();
    zero_entry[0] = 0;
    let zero_with_delta = format4_indirect_upper_sub(6, 2, &zero_entry);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &zero_with_delta)])).is_none(),
        "raw 0 glyphIdArray entry with non-zero idDelta must map to 0 and reject"
    );

    // Odd idRangeOffset = 5 (with extra trailing word so byte addressing stays in bounds) must be rejected.
    let mut padded_gids: Vec<u16> = (12..=37).collect();
    padded_gids.push(37);
    let odd_offset = format4_indirect_upper_sub(5, 0, &padded_gids);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &odd_offset)])).is_none(),
        "odd idRangeOffset=5 must be rejected"
    );

    // Pre-glyphIdArray even idRangeOffset = 4 (< 2 * rem_segs = 6) points into idRangeOffset[] and must be rejected.
    let pre_array = format4_indirect_upper_sub(4, 0, &direct_gids);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &pre_array)])).is_none(),
        "pre-glyphIdArray idRangeOffset must be rejected"
    );

    // Out-of-bounds idRangeOffset = 8 (starts at word 1 of 26-word array, so 'Z' hits word 26) must be rejected.
    let oob_array = format4_indirect_upper_sub(8, 0, &direct_gids);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 1, &oob_array)])).is_none(),
        "idRangeOffset addressing past glyphIdArray end must be rejected"
    );
}

#[test]
fn sfnt_format12_rejects_overlapping_unsorted_and_inverted_groups() {
    let valid = format12_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
    ]);
    assert!(alias_cmap(wrap_cmaps(&[(3, 10, &valid)])).is_some());

    let dup_overlap = format12_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x41, 0x5A, 1),
        (0x61, 0x7A, 38),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 10, &dup_overlap)])).is_none(),
        "overlapping Format 12 group must be rejected"
    );

    let unsorted = format12_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x61, 0x7A, 38),
        (0x41, 0x5A, 12),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 10, &unsorted)])).is_none(),
        "unsorted Format 12 groups must be rejected"
    );

    let inverted = format12_sub(&[
        (0x20, 0x20, 1),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
        (0x85, 0x80, 1),
    ]);
    assert!(
        alias_cmap(wrap_cmaps(&[(3, 10, &inverted)])).is_none(),
        "Format 12 group with start > end must be rejected"
    );
}
