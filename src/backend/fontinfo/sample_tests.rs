use super::*;
use crate::backend::testdir::TestDir;
use std::path::Path;

const BOARD: &str = "The quick brown fox jumps over the lazy dog";

fn ranges_for(text: &str) -> Vec<(u32, u32)> {
    merged(text.chars().map(|c| (u32::from(c), u32::from(c))).collect())
}

fn ranges(path: &Path) -> Vec<(u32, u32)> {
    let (mut file, meta) = crate::backend::regfile::open_if_regular_with_meta(path, 0).unwrap();
    let dir = super::super::directory(&mut file, meta.len()).unwrap_or_default();
    ranges_in(&mut file, meta.len(), &dir)
}

// One sfnt with only a cmap: a (3,1) format 4 record over the given segments.
pub(crate) fn font_with(segments: &[(u16, u16)]) -> Vec<u8> {
    let cmap = cmap_with(&[(3, 1, 0)], &[format_4(segments)]);
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    for v in [1u16, 16, 0, 0] {
        out.extend(v.to_be_bytes());
    }
    out.extend(b"cmap");
    out.extend(0u32.to_be_bytes());
    out.extend(28u32.to_be_bytes());
    out.extend((cmap.len() as u32).to_be_bytes());
    out.extend(cmap);
    out
}

fn format_4(segments: &[(u16, u16)]) -> Vec<u8> {
    let mut segs = segments.to_vec();
    segs.push((0xFFFF, 0xFFFF));
    let n = segs.len() as u16;
    let mut sub = Vec::new();
    for v in [4u16, 16 + 8 * n, 0, 2 * n, 0, 0, 0] {
        sub.extend(v.to_be_bytes());
    }
    segs.iter()
        .for_each(|(_, end)| sub.extend(end.to_be_bytes()));
    sub.extend(0u16.to_be_bytes());
    segs.iter()
        .for_each(|(start, _)| sub.extend(start.to_be_bytes()));
    segs.iter().for_each(|_| sub.extend(1u16.to_be_bytes()));
    segs.iter().for_each(|_| sub.extend(0u16.to_be_bytes()));
    sub
}

fn format_12(groups: &[(u32, u32, u32)]) -> Vec<u8> {
    let mut sub = vec![0, 12, 0, 0];
    sub.extend((16 + 12 * groups.len() as u32).to_be_bytes());
    sub.extend(0u32.to_be_bytes());
    sub.extend((groups.len() as u32).to_be_bytes());
    for &(first, last, glyph) in groups {
        for value in [first, last, glyph] {
            sub.extend(value.to_be_bytes());
        }
    }
    sub
}

fn cmap_with(records: &[(u16, u16, usize)], subtables: &[Vec<u8>]) -> Vec<u8> {
    let mut cmap = vec![0, 0];
    cmap.extend((records.len() as u16).to_be_bytes());
    let mut offsets = Vec::new();
    let mut offset = 4 + 8 * records.len() as u32;
    for subtable in subtables {
        offsets.push(offset);
        offset += subtable.len() as u32;
    }
    for &(platform, encoding, table) in records {
        cmap.extend(platform.to_be_bytes());
        cmap.extend(encoding.to_be_bytes());
        cmap.extend(offsets[table].to_be_bytes());
    }
    cmap.extend(subtables.iter().flatten().copied());
    cmap
}

#[test]
fn a_font_that_covers_the_board_sentence_keeps_it() {
    assert_eq!(choose(BOARD, &[(0x20, 0x7e)]), BOARD);
    // An unreadable cmap keeps the sentence too.
    assert_eq!(choose(BOARD, &[]), BOARD);
}

#[test]
fn a_wholly_invisible_request_uses_the_specimen_but_keeps_joiners_in_words() {
    let ranges = [(0x20, 0x7e), (0x200b, 0x200f), (0xfe0f, 0xfe0f)];
    for invisible in ["   ", "\u{200b}", " \u{200d}\u{fe0f} "] {
        assert_eq!(native_text(invisible, &ranges), Some(BOARD));
        assert_eq!(
            fallback_text(invisible, &[(0x2500, 0x2501)], true),
            "\u{2500}\u{2501}"
        );
    }
    let visible = "f\u{200d}i";
    assert_eq!(native_text(visible, &ranges), Some(visible));
    assert_eq!(fallback_text(visible, &ranges, true), visible);
}

#[test]
fn a_georgian_font_draws_the_georgian_alphabet() {
    let d = TestDir::new("font-sample-georgian");
    let path = d.join("Georgian.ttf");
    std::fs::write(&path, font_with(&[(0x20, 0x40), (0x10D0, 0x10FF)])).unwrap();
    let ranges = ranges(&path);
    assert_eq!(ranges, vec![(0x20, 0x40), (0x10D0, 0x10FF)]);
    let sample = choose(BOARD, &ranges);
    assert!(
        sample.starts_with('\u{10D0}') && sample.chars().count() == 33,
        "{sample}"
    );
}

#[test]
fn a_cyrillic_font_draws_its_pangram_and_any_other_script_its_first_letters() {
    let cyrillic = choose(BOARD, &[(0x20, 0x40), (0x0400, 0x04FF)]);
    assert!(cyrillic.starts_with('\u{0421}'), "{cyrillic}");
    let ethiopic = choose(BOARD, &[(0x1200, 0x137C)]);
    assert_eq!(ethiopic.chars().count(), RUN);
    assert!(ethiopic
        .chars()
        .all(|c| ('\u{1200}'..='\u{137C}').contains(&c)));
    // A font with no letters at all keeps the sentence rather than drawing nothing.
    assert_eq!(choose(BOARD, &[(0x2500, 0x257F)]), BOARD);
}

#[test]
fn a_file_with_no_cmap_reads_no_ranges() {
    let d = TestDir::new("font-sample-none");
    assert!(ranges(&d.file("Fake.ttf", "not a font")).is_empty());
}

#[test]
fn a_format_4_segment_does_not_claim_a_glyph_zero_hole() {
    let dir = TestDir::new("font-cmap-hole");
    let path = dir.join("hole.ttf");
    let mut font = font_with(&[(0x20, 0x7e)]);
    // Replace segment 0's delta with -'A', so the otherwise continuous ASCII range has one hole.
    let delta = 28 + 12 + 16 + 4 * 2;
    font[delta..delta + 2].copy_from_slice(&0u16.wrapping_sub(u16::from(b'A')).to_be_bytes());
    std::fs::write(&path, font).unwrap();
    let ranges = ranges(&path);
    assert_eq!(ranges, vec![(0x20, 0x40), (0x42, 0x7e)]);
    assert!(native_text(BOARD, &ranges).is_none());
}

// The installed font the soak found blank, when this box has it.
#[test]
fn noto_serif_georgian_gets_a_georgian_sample() {
    let path = Path::new("/usr/share/fonts/noto/NotoSerifGeorgian-Regular.ttf");
    if !path.is_file() {
        return;
    }
    let sample = choose(BOARD, &ranges(path));
    assert!(
        sample.chars().all(|c| c.is_whitespace()
            || ('\u{10A0}'..='\u{10FF}').contains(&c)
            || ('\u{1C90}'..='\u{1CBF}').contains(&c)),
        "{sample}"
    );
}

// A crafted cmap: groups past Unicode, reversed, and the same private-use block many times over.
#[test]
fn crafted_groups_are_clamped_and_joined() {
    let mut groups = vec![(0x11_0000, u32::MAX), (0x50, 0x40), (0x10_FFF0, u32::MAX)];
    groups.extend(std::iter::repeat_n((0xE000, 0xF8FF), 1000));
    groups.push((0xF900, 0xF9FF));
    assert_eq!(
        merged(groups),
        vec![(0xE000, 0xF9FF), (0x10_FFF0, 0x10_FFFF)]
    );
}

#[test]
fn sheet_prefers_covered_natural_text_but_keeps_an_explicit_sample() {
    for phrase in [
        "\u{627}\u{644}\u{62e}\u{637} \u{627}\u{644}\u{639}\u{631}\u{628}\u{64a} \u{62c}\u{645}\u{64a}\u{644}",
        "\u{6cc}\u{6c1} \u{627}\u{6cc}\u{6a9} \u{62e}\u{648}\u{628} \u{635}\u{648}\u{631}\u{62a} \u{62e}\u{637} \u{6c1}\u{6d2}",
        "\u{926}\u{947}\u{935}\u{928}\u{93e}\u{917}\u{930}\u{940} \u{932}\u{93f}\u{92a}\u{93f} \u{915}\u{93e} \u{928}\u{92e}\u{942}\u{928}\u{93e}",
        "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6587}\u{5b57}\u{898b}\u{672c}",
        "\u{1f600}\u{1f98b}\u{1f33f}\u{1f34b}\u{1f680}",
    ] {
        // Cover precisely this phrase, not the earlier candidates in the list.
        let ranges = ranges_for(phrase);
        let first = &phrase[..phrase.chars().next().unwrap().len_utf8()];
        for column in [false, true] {
            assert_eq!(fallback_text(BOARD, &ranges, column), phrase);
            assert_eq!(fallback_text(first, &ranges, column), first);
        }
    }
}

#[test]
fn duployan_default_uses_the_verified_short_pair_instead_of_a_full_run() {
    let ranges = [(0x20, 0x20), (0xba, 0xba), (0x1bc00, 0x1bc5f)];
    assert_eq!(choose(BOARD, &ranges).chars().count(), RUN);
    for column in [false, true] {
        assert_eq!(fallback_text(BOARD, &ranges, column), "\u{1bc02} \u{1bc03}");
        assert_eq!(
            fallback_text("\u{1bc04} \u{1bc05}", &ranges, column),
            "\u{1bc04} \u{1bc05}"
        );
    }
}

#[test]
fn specialty_defaults_only_replace_the_board_on_partial_ascii_faces() {
    for sample in [
        "\u{dc3}\u{dd2}\u{d82}\u{dc4}\u{dbd} \u{d85}\u{d9a}\u{dd4}\u{dbb}\u{dd4}",
        "\u{2211} \u{220f} \u{221a} \u{221e} \u{222b} \u{2260} \u{2264} \u{2265}",
        "\u{2302} \u{2305} \u{2306} \u{2307} \u{2308} \u{230b}",
    ] {
        let mut partial = ranges_for(&format!("{BOARD}{sample}"));
        for column in [false, true] {
            assert_eq!(fallback_text(BOARD, &partial, column), sample);
            assert_eq!(fallback_text("quick fox", &partial, column), "quick fox");
            assert_eq!(native_text(BOARD, &partial), None);
        }
        partial.push((0x20, 0x7e));
        let full = merged(partial);
        assert_eq!(native_text(BOARD, &full), Some(BOARD));
        assert_eq!(fallback_text(BOARD, &full, true), BOARD);
    }
}

#[test]
fn sparse_letters_yield_to_a_richer_visible_symbol_run_after_icons() {
    let mut ranges = [(0x627, 0x627), (0x1ec71, 0x1ec7a)].to_vec();
    assert_eq!(choose(BOARD, &ranges), "\u{627}");
    assert_eq!(fallback_text(BOARD, &ranges, false), "\u{1ec71}\u{1ec72}\u{1ec73}\u{1ec74}\u{1ec75}\u{1ec76}\u{1ec77}\u{1ec78}\u{1ec79}\u{1ec7a}");
    assert_eq!(
        fallback_text(BOARD, &ranges, true),
        "\u{1ec71}\u{1ec72}\u{1ec74}\u{1ec76}\u{1ec78}\u{1ec7a}"
    );
    assert_eq!(fallback_text("\u{627}", &ranges, true), "\u{627}");
    ranges.insert(1, (0xe900, 0xe901));
    assert_eq!(fallback_text(BOARD, &ranges, true), "\u{e900}\u{e901}");
    assert_eq!(fallback_text(BOARD, &ranges[..1], false), "\u{627}");
}

#[test]
fn generated_runs_skip_invisible_characters_and_standalone_marks() {
    let ranges =
        ranges_for("\u{0345}\u{115f}\u{200b}\u{fe0f}\u{25cc}|\u{1cf00}\u{1cf01}\u{1cf50}\u{1cf51}");
    for column in [false, true] {
        assert_eq!(fallback_text(BOARD, &ranges, column), "|\u{1cf50}\u{1cf51}");
    }
    assert_eq!(
        fallback_text("\u{25cc}\u{1cf00}", &ranges, true),
        "\u{25cc}\u{1cf00}"
    );
    let letters = ranges_for("\u{0345}\u{115f}\u{1b05}\u{1b06}");
    assert_eq!(fallback_text(BOARD, &letters, false), "\u{1b05}\u{1b06}");
    assert_eq!(fallback_text(BOARD, &ranges_for("!?"), true), "!?");
}

#[test]
fn sparse_ligature_letters_yield_to_mapped_icons_on_the_sheet_only() {
    let ranges = [
        (0x61, 0x61),
        (0x63, 0x63),
        (0x68, 0x68),
        (0x6d, 0x6d),
        (0x6f, 0x6f),
        (0x72, 0x72),
        (0x79, 0x79),
        (0xe900, 0xe901),
        (0xf0000, 0xf0000),
        (0x100000, 0x100000),
    ];
    assert_eq!(choose(BOARD, &ranges), "achmory");
    for column in [false, true] {
        assert_eq!(
            fallback_text(BOARD, &ranges, column),
            "\u{e900}\u{e901}\u{f0000}\u{100000}"
        );
        assert_eq!(fallback_text("omarchy", &ranges, column), "omarchy");
        assert_eq!(
            fallback_text(BOARD, &[(0x2500, 0x2501)], column),
            "\u{2500}\u{2501}"
        );
    }
    let with_alphabet = [(0x61, 0x68), (0xe900, 0xe901)];
    assert_eq!(fallback_text(BOARD, &with_alphabet, false), "abcdefgh");
    assert_eq!(fallback_text(BOARD, &with_alphabet, true), "abcefh");
}

#[test]
fn column_symbol_run_samples_across_the_covered_run_without_crossing_cmap_holes() {
    let ranges = [(0x2500, 0x2507), (0x2580, 0x25a7)];
    let full_run: String = (0x2500..=0x2507)
        .chain(0x2580..=0x2597)
        .map(|code| char::from_u32(code).unwrap())
        .collect();
    assert_eq!(fallback_text(BOARD, &ranges, false), full_run);
    assert_eq!(
        fallback_text(BOARD, &ranges, true),
        "\u{2500}\u{2506}\u{2584}\u{258a}\u{2590}\u{2597}"
    );
    assert_eq!(fallback_text(&full_run, &ranges, true), full_run);
}

#[test]
fn column_shortens_synthesized_alphabets_and_numerals_but_keeps_words() {
    // Noto Sans Symbols 2 enters choose()'s alphabetic fallback through these numerals.
    let numerals = [(0x10140, 0x1015f)];
    let legacy = choose(BOARD, &numerals);
    assert_eq!(legacy.chars().count(), RUN);
    assert_eq!(fallback_text(BOARD, &numerals, false), legacy);
    assert_eq!(
        fallback_text(BOARD, &numerals, true),
        "\u{10140}\u{10146}\u{1014c}\u{10152}\u{10158}\u{1015f}"
    );
    assert_eq!(fallback_text(&legacy, &numerals, true), legacy);

    let ethiopic = [(0x1200, 0x137c)];
    let full = choose(BOARD, &ethiopic);
    assert_eq!(fallback_text(BOARD, &ethiopic, false), full);
    assert_eq!(
        fallback_text(BOARD, &ethiopic, true),
        "\u{1200}\u{1206}\u{120c}\u{1212}\u{1218}\u{121f}"
    );
    assert_eq!(fallback_text(&full, &ethiopic, true), full);

    let cyrillic = [(0x0400, 0x04ff)];
    assert_eq!(
        fallback_text(BOARD, &cyrillic, true),
        choose(BOARD, &cyrillic)
    );
}

#[test]
fn column_icon_run_samples_mapped_private_use_glyphs_across_planes() {
    let ranges = [
        (0x61, 0x63),
        (0xe900, 0xe905),
        (0xf0000, 0xf0005),
        (0x100000, 0x100020),
    ];
    let full_run: String = (0xe900..=0xe905)
        .chain(0xf0000..=0xf0005)
        .chain(0x100000..=0x100013)
        .map(|code| char::from_u32(code).unwrap())
        .collect();
    assert_eq!(fallback_text(BOARD, &ranges, false), full_run);
    assert_eq!(
        fallback_text(BOARD, &ranges, true),
        "\u{e900}\u{f0000}\u{100000}\u{100006}\u{10000c}\u{100013}"
    );
    assert_eq!(fallback_text(&full_run, &ranges, true), full_run);
}

#[test]
fn full_unicode_subtable_keeps_supplementary_cjk_and_skips_glyph_zero() {
    let cmap = cmap_with(
        &[(3, 1, 0), (3, 10, 1), (0, 4, 1)],
        &[
            format_4(&[(0x20, 0x7e)]),
            format_12(&[(0x4e00, 0x9fff, 42), (0x20000, 0x20003, 0)]),
        ],
    );
    let mut work = 3;
    assert_eq!(
        cmap_ranges(&cmap, &mut work),
        Some(vec![(0x4e00, 0x9fff), (0x20001, 0x20003)])
    );
    assert_eq!(work, 0);
}

#[test]
fn rejected_groups_segments_and_glyphs_share_budget_across_distinct_subtables() {
    // A format 4 candidate reads an indexed glyph run, then hits a reversed segment.
    let mut bad = format_4(&[(0x21, 0x23), (0x50, 0x40)]);
    let first_offset = 16 + 6 * 3;
    bad[first_offset..first_offset + 2].copy_from_slice(&6u16.to_be_bytes());
    bad.extend([0, 1, 0, 0, 0, 2]);
    let size = (bad.len() as u16).to_be_bytes();
    bad[2..4].copy_from_slice(&size);
    let cmap = cmap_with(
        &[(3, 10, 0), (3, 10, 1), (0, 4, 1), (3, 1, 1), (3, 0, 2)],
        &[
            format_12(&[(0x11_0000, 0x11_0001, 1), (0x50, 0x40, 1)]),
            bad,
            format_4(&[(0xf020, 0xf021)]),
        ],
    );
    let mut exact = 12; // three attempts + two groups + four segments + three indexed glyphs
    assert_eq!(cmap_ranges(&cmap, &mut exact), Some(vec![(0xf020, 0xf021)]));
    assert_eq!(exact, 0);
    let mut short = 11;
    assert_eq!(cmap_ranges(&cmap, &mut short), None);
    assert_eq!(short, 0);
}
