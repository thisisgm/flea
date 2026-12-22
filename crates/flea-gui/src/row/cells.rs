//! Display cells: how many monospace columns a name paints, counted per grapheme cluster.
use unicode_bidi::{bidi_class, BidiClass};
use unicode_segmentation::UnicodeSegmentation;

const WIDE: [(u32, u32); 16] = [
    (0x1100, 0x115F),
    (0x2E80, 0x303E),
    (0x3041, 0x33FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0xA4CF),
    (0xAC00, 0xD7A3),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE19),
    (0xFE30, 0xFE4F),
    (0xFF00, 0xFF60),
    (0xFFE0, 0xFFE6),
    (0x20000, 0x3FFFD),
    (0x2600, 0x26FF),
    (0x2700, 0x27BF),
    (0x2B00, 0x2BFF),
    (0x1F000, 0x1FAFF),
];

/// Scripts whose fallback face stacks marks above and below the letter and whose advance is not one cell: Indic, Thai, Lao, Tibetan, Myanmar, Ethiopic, Khmer and their neighbours. Hangul Jamo sits between the first two ranges.
const TALL: [(u32, u32); 4] = [
    (0x0900, 0x10FF),
    (0x1200, 0x1CFF),
    (0xA800, 0xABFF),
    (0x11000, 0x11FFF),
];

/// The Khmer sign that turns the consonant after it into a subscript.
const COENG: char = '\u{17d2}';

fn within(ch: char, ranges: &[(u32, u32)]) -> bool {
    let code = ch as u32;
    ranges
        .iter()
        .any(|&(low, high)| (low..=high).contains(&code))
}

/// Format.js cellWidthOf(): East Asian wide, fullwidth and emoji paint two cells, all else one.
pub fn cells_of(ch: char) -> usize {
    if ch as u32 >= 0x1100 && within(ch, &WIDE) {
        2
    } else {
        1
    }
}

/// A text some tall script writes, so its lines need more room and its advances come from shaping.
pub(crate) fn is_tall(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(|ch| within(ch, &TALL))
}

/// A zero-width format character: ZWSP, the joiners, the direction marks, the invisible operators and the BOM.
fn is_format(ch: char) -> bool {
    matches!(ch, '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

// Unicode gives every nonspacing and enclosing mark the NSM class; a Khmer vowel sign rides its base as well.
fn is_mark(ch: char) -> bool {
    matches!(ch, '\u{17b4}'..='\u{17d3}' | '\u{17dd}')
        || (ch >= '\u{300}' && bidi_class(ch) == BidiClass::NSM)
}

/// Clusters and their cells, cut only between grapheme clusters, so a Thai vowel or a Khmer subscript is never cut from its letter.
pub(super) fn units(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    text.grapheme_indices(true)
        .map(|(at, unit)| (at, unit_cells(unit)))
}

/// A name cluster's cells: marks, zero-width characters and Khmer subscripts ride free, and only a lone ZWSP or its like paints nothing.
pub(crate) fn unit_cells(unit: &str) -> usize {
    let (mut cells, mut subscript) = (0, false);
    for ch in unit.chars() {
        if is_format(ch) || is_mark(ch) {
            subscript = ch == COENG;
        } else if !std::mem::take(&mut subscript) {
            cells += cells_of(ch);
        }
    }
    if cells == 0 && !unit.chars().all(is_format) {
        1
    } else {
        cells
    }
}

/// A cluster's columns in wrapped document text, where every cluster takes a column and only a U+0300 to U+036F mark rides free.
pub(crate) fn wrap_cells(unit: &str) -> usize {
    let cells: usize = unit
        .chars()
        .filter(|ch| !('\u{300}'..='\u{36f}').contains(ch))
        .map(cells_of)
        .sum();
    cells.max(1)
}

/// A text's cells, summed over its units.
pub fn cell_count(text: &str) -> usize {
    if text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        text.len()
    } else {
        units(text).map(|unit| unit.1).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_805_marks_and_zero_width_characters_take_no_cells() {
        for (unit, cells) in [
            ("\u{179f}\u{17d2}\u{178f}\u{17d2}\u{179a}", 1),
            ("\u{1790}\u{17d2}\u{1793}\u{17b6}", 1),
            ("\u{1780}\u{17c6}", 1),
            ("\u{e17}\u{e35}\u{e48}", 1),
            ("\u{915}\u{94d}\u{937}", 2),
            ("\u{628}\u{64e}", 1),
            ("\u{5d1}\u{5b8}", 1),
            ("a\u{20dd}", 1),
            ("\u{2764}\u{fe0f}", 2),
            ("\u{8cc7}", 2),
            ("\u{ff21}", 2),
            ("\u{1f389}", 2),
            ("\u{200b}", 0),
            ("\u{200c}", 0),
            ("\u{200d}", 0),
            ("\u{feff}", 0),
            // A mark with no letter under it still paints on a dotted circle.
            ("\u{17d2}", 1),
            ("\u{301}", 1),
        ] {
            assert_eq!(unit.graphemes(true).count(), 1, "{unit:?}");
            assert_eq!(unit_cells(unit), cells, "{unit:?}");
        }
    }

    #[test]
    fn issue_805_tall_scripts_leave_latin_cjk_and_bidi_names_alone() {
        for text in ["\u{1780}.pdf", "a \u{e01}", "\u{915}", "\u{1000}"] {
            assert!(is_tall(text), "{text:?}");
        }
        for text in [
            "notes.txt",
            "cafe\u{301}",
            "\u{434}\u{43e}\u{43a}",
            "\u{8cc7}\u{6599}",
            "\u{d55c}\u{1112}\u{1161}",
            "\u{5d0}\u{628}",
            "\u{1f389}",
        ] {
            assert!(!is_tall(text), "{text:?}");
        }
    }
}
