// Pick specimen text from the first face's cmap.
use super::{be16, be32, bytes_at, table_in};
use flea::ui_logic_doc_preview::font::SAMPLE_TEXT as LATIN_PANGRAM;
use icu_properties::{
    props::{DefaultIgnorableCodePoint, GeneralCategory, GeneralCategoryGroup},
    CodePointMapData, CodePointSetData,
};
use std::collections::HashSet;
use std::io::{Read, Seek};

// A CJK cmap is a few hundred KB; one past this is not read.
const CMAP_CAP: u64 = 1 << 20;
// Enough for any single supported subtable under CMAP_CAP, shared by all attempts.
const CMAP_WORK: usize = 1 << 18;
// Letters the last fallback takes from the cmap, about the board sentence's length.
const RUN: usize = 32;
// Long glyph runs shrink to tiny, nearly equal sizes in the preview column.
const COLUMN_GLYPHS: usize = 6;
const SPARSE_ALPHABET: usize = 8;
// Real words exercise joining, marks and shaping in fonts that cannot draw the board's text.
const SCRIPT_SAMPLES: &[&str] = &[
    "\u{627}\u{644}\u{62e}\u{637} \u{627}\u{644}\u{639}\u{631}\u{628}\u{64a} \u{62c}\u{645}\u{64a}\u{644}",
    "\u{6cc}\u{6c1} \u{627}\u{6cc}\u{6a9} \u{62e}\u{648}\u{628} \u{635}\u{648}\u{631}\u{62a} \u{62e}\u{637} \u{6c1}\u{6d2}",
    "\u{5d3}\u{5d5}\u{5d2}\u{5de}\u{5d4} \u{5dc}\u{5db}\u{5ea}\u{5d1} \u{5e2}\u{5d1}\u{5e8}\u{5d9}",
    "\u{926}\u{947}\u{935}\u{928}\u{93e}\u{917}\u{930}\u{940} \u{932}\u{93f}\u{92a}\u{93f} \u{915}\u{93e} \u{928}\u{92e}\u{942}\u{928}\u{93e}",
    "\u{9ac}\u{9be}\u{982}\u{9b2}\u{9be} \u{9b2}\u{9bf}\u{9aa}\u{9bf}\u{9b0} \u{9a8}\u{9ae}\u{9c1}\u{9a8}\u{9be}",
    "\u{e15}\u{e31}\u{e27}\u{e2d}\u{e22}\u{e48}\u{e32}\u{e07}\u{e2d}\u{e31}\u{e01}\u{e29}\u{e23}\u{e44}\u{e17}\u{e22}",
    "\u{10e5}\u{10d0}\u{10e0}\u{10d7}\u{10e3}\u{10da}\u{10d8} \u{10d0}\u{10dc}\u{10d1}\u{10d0}\u{10dc}\u{10d8}",
    "\u{540}\u{561}\u{575}\u{565}\u{580}\u{565}\u{576} \u{563}\u{580}\u{56b} \u{576}\u{574}\u{578}\u{582}\u{577}",
    "\u{ba4}\u{bae}\u{bbf}\u{bb4}\u{bcd} \u{b8e}\u{bb4}\u{bc1}\u{ba4}\u{bcd}\u{ba4}\u{bc1} \u{b85}\u{bb4}\u{b95}\u{bc1}",
    "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{6587}\u{5b57}\u{898b}\u{672c}",
    "\u{d55c}\u{ae00} \u{ae00}\u{af34} \u{bcf4}\u{ae30}",
    "\u{5b57}\u{4f53}\u{4e4b}\u{7f8e}",
    "\u{5b57}\u{9ad4}\u{4e4b}\u{7f8e}",
    "\u{1f600}\u{1f98b}\u{1f33f}\u{1f34b}\u{1f680}",
    // Longer runs of Duployan can expand past the shaper's glyph budget.
    "\u{1bc02} \u{1bc03}",
];
// Some specialized faces cover the Latin sentence but lack a full ASCII sheet.
const SPECIALTY_SAMPLES: &[&str] = &[
    "\u{dc3}\u{dd2}\u{d82}\u{dc4}\u{dbd} \u{d85}\u{d9a}\u{dd4}\u{dbb}\u{dd4}",
    "\u{2211} \u{220f} \u{221a} \u{221e} \u{222b} \u{2260} \u{2264} \u{2265}",
    "\u{2302} \u{2305} \u{2306} \u{2307} \u{2308} \u{230b}",
];
// Tried in order once the board's sentence is not covered: two pangrams, then alphabets as code point ranges.
const SENTENCES: [&str; 2] = [
    "Ξεσκεπάζω την ψυχοφθόρα βδελυγμία",
    "Съешь же ещё этих мягких французских булок",
];
const ALPHABETS: [(u32, u32); 6] = [
    (0x10D0, 0x10F0), // Georgian Mkhedruli
    (0x0561, 0x0586), // Armenian
    (0x05D0, 0x05EA), // Hebrew
    (0x0E01, 0x0E2E), // Thai consonants
    (0x0915, 0x0939), // Devanagari consonants
    (0x0985, 0x09B9), // Bengali letters
];

// Empty when the cmap cannot be read, which keeps the requested sentence.
pub(super) fn ranges_in(file: &mut (impl Read + Seek), len: u64, dir: &[u8]) -> Vec<(u32, u32)> {
    read(file, len, dir).unwrap_or_default()
}

// Sample input: ranges [(0x20, 0x7e)] keep "The quick brown fox"; [(0x10d0, 0x10f0)] give the Georgian alphabet.
pub fn choose(text: &str, ranges: &[(u32, u32)]) -> String {
    let covered = |c: char| c.is_whitespace() || maps(ranges, c);
    if ranges.is_empty() || text.chars().all(covered) {
        return text.to_string();
    }
    if let Some(sentence) = SENTENCES.iter().find(|s| s.chars().all(covered)) {
        return sentence.to_string();
    }
    if let Some(letters) = covered_alphabet(covered) {
        return letters;
    }
    let letters: String = ranges
        .iter()
        .flat_map(|&(first, last)| first..=last)
        .filter_map(char::from_u32)
        .filter(|c| c.is_alphabetic())
        .take(RUN)
        .collect();
    if letters.is_empty() {
        text.to_string()
    } else {
        letters
    }
}

fn covered_alphabet(covered: impl Fn(char) -> bool) -> Option<String> {
    ALPHABETS
        .iter()
        .map(|&(first, last)| {
            (first..=last)
                .filter_map(char::from_u32)
                .collect::<String>()
        })
        .find(|letters| letters.chars().all(&covered))
}

fn maps(ranges: &[(u32, u32)], c: char) -> bool {
    // The cmap ranges are sorted, joined and disjoint.
    let code = u32::from(c);
    let after = ranges.partition_point(|(first, _)| *first <= code);
    after != 0 && code <= ranges[after - 1].1
}

// A mapped zero-width space alone produces an inkless row. Leave joiners and
// variation selectors intact when they accompany visible characters.
fn specimen_text(text: &str) -> &str {
    let ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    if text
        .chars()
        .any(|c| !c.is_whitespace() && !ignorable.contains(c))
    {
        text
    } else {
        LATIN_PANGRAM
    }
}

// The native sheet and code specimen include ASCII letters, numbers and punctuation.
pub(super) fn native_text<'a>(text: &'a str, ranges: &[(u32, u32)]) -> Option<&'a str> {
    if !(' '..='~').all(|c| maps(ranges, c)) {
        return None;
    }
    let text = specimen_text(text);
    Some(if text.chars().all(|c| maps(ranges, c)) {
        text
    } else {
        LATIN_PANGRAM
    })
}

pub(super) fn fallback_text(text: &str, ranges: &[(u32, u32)], column: bool) -> String {
    let text = specimen_text(text);
    let covered = |c: char| c.is_whitespace() || maps(ranges, c);
    let has_requested = text.chars().all(covered);
    if has_requested
        && text == LATIN_PANGRAM
        && native_text(text, ranges).is_none()
        && let Some(&sample) = SPECIALTY_SAMPLES.iter().find(|s| s.chars().all(covered))
    {
        return sample.to_string();
    }
    if ranges.is_empty() || has_requested {
        return text.to_string();
    }
    if let Some(&sample) = SCRIPT_SAMPLES
        .iter()
        .chain(SPECIALTY_SAMPLES)
        .chain(&SENTENCES)
        .find(|s| s.chars().all(covered))
    {
        return sample.to_string();
    }
    let ignorable = CodePointSetData::new::<DefaultIgnorableCodePoint>();
    let category = CodePointMapData::<GeneralCategory>::new();
    let mapped = || {
        ranges
            .iter()
            .flat_map(|&(first, last)| first..=last)
            .filter_map(char::from_u32)
            // Dotted circle is a placeholder for marks. Keep label escapes out too.
            .filter(|&c| !ignorable.contains(c) && !matches!(c, '\u{25cc}' | '\\' | '@'))
    };
    let letters = covered_alphabet(covered).unwrap_or_else(|| {
        mapped()
            .filter(|&c| {
                let cat = category.get(c);
                GeneralCategoryGroup::Letter.contains(cat) || cat == GeneralCategory::LetterNumber
            })
            .take(RUN)
            .collect()
    });
    let letter_count = letters.chars().count();
    if letter_count < SPARSE_ALPHABET {
        // A handful of mapped letters may only trigger ligatures and have no ink on their own.
        let icons: String = mapped()
            .filter(|&c| category.get(c) == GeneralCategory::PrivateUse)
            .take(RUN)
            .collect();
        if !icons.is_empty() {
            return fit_run(icons, column);
        }
        let symbols: String = mapped()
            .filter(|&c| {
                let cat = category.get(c);
                GeneralCategoryGroup::Number.contains(cat)
                    || GeneralCategoryGroup::Symbol.contains(cat)
            })
            .take(RUN)
            .collect();
        if symbols.chars().count() > letter_count {
            return fit_run(symbols, column);
        }
    }
    if !letters.is_empty() {
        return fit_run(letters, column);
    }
    let punctuation: String = mapped()
        .filter(|&c| GeneralCategoryGroup::Punctuation.contains(category.get(c)))
        .take(RUN)
        .collect();
    if punctuation.is_empty() {
        return text.to_string();
    }
    fit_run(punctuation, column)
}

fn fit_run(run: String, column: bool) -> String {
    if !column || run.chars().count() <= COLUMN_GLYPHS {
        return run;
    }
    // Sample across the same bounded run as Quick Look, including both ends.
    let run: Vec<_> = run.chars().collect();
    (0..COLUMN_GLYPHS)
        .map(|index| run[index * (run.len() - 1) / (COLUMN_GLYPHS - 1)])
        .collect()
}

// Sample input: a cmap with a (3,10) format 12 record and a (3,1) format 4 record; the full-repertoire one is read.
fn read<R: Read + Seek>(r: &mut R, len: u64, dir: &[u8]) -> Option<Vec<(u32, u32)>> {
    let (off, size) = table_in(dir, b"cmap").filter(|(_, size)| *size <= CMAP_CAP)?;
    let cmap = bytes_at(r, len, off, size)?;
    let mut work = CMAP_WORK;
    cmap_ranges(&cmap, &mut work)
}

fn cmap_ranges(cmap: &[u8], work: &mut usize) -> Option<Vec<(u32, u32)>> {
    let count = usize::from(be16(cmap, 2)?);
    let data_start = 4 + 8 * count;
    // Best first: Unicode full repertoire, Unicode BMP, then a symbol font's own codes.
    let rank = |platform, encoding| match (platform, encoding) {
        (3, 10) | (0, 4) | (0, 6) => Some(0),
        (3, 1) | (0, 0..=3) => Some(1),
        (3, 0) => Some(2),
        _ => None,
    };
    let mut records: Vec<(u8, usize)> = cmap
        .get(4..data_start)?
        .as_chunks::<8>()
        .0
        .iter()
        .filter_map(|record| {
            let at = usize::try_from(be32(record, 4)?).ok()?;
            if !(data_start..cmap.len()).contains(&at) {
                return None;
            }
            Some((rank(be16(record, 0)?, be16(record, 2)?)?, at))
        })
        .collect();
    records.sort_unstable();
    let mut seen = HashSet::new();
    for (_, at) in records {
        if !seen.insert(at) {
            continue;
        }
        spend(work, 1)?;
        if let Some(ranges) = subtable(cmap, at, work)
            .map(merged)
            .filter(|r| !r.is_empty())
        {
            return Some(ranges);
        }
    }
    None
}

fn spend(work: &mut usize, units: usize) -> Option<()> {
    if units > *work {
        *work = 0;
        return None;
    }
    *work -= units;
    Some(())
}

// The ranges clamped to Unicode, sorted and joined, so a crafted cmap's groups walk each code point at most once.
fn merged(mut ranges: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    let last_char = u32::from(char::MAX);
    ranges.retain(|&(first, last)| first <= last && first <= last_char);
    ranges.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
    for (first, last) in ranges {
        let last = last.min(last_char);
        match out.last_mut() {
            Some(joined) if first <= joined.1.saturating_add(1) => joined.1 = joined.1.max(last),
            _ => out.push((first, last)),
        }
    }
    out
}

// Sample input: format 12 is 00 0C, pad, length, language, group count, then start, end, glyph (u32 each) per group; format 4 is 00 04, length, language, 2 x segments, three search fields, then ends, a pad, starts.
// Format 12 groups or format 4 segments as code point ranges; any other format is skipped.
fn subtable(cmap: &[u8], at: usize, work: &mut usize) -> Option<Vec<(u32, u32)>> {
    match be16(cmap, at)? {
        12 => {
            let size = usize::try_from(be32(cmap, at + 4)?).ok()?;
            let table = cmap.get(at..at.checked_add(size)?)?;
            let count = usize::try_from(be32(table, 12)?).ok()?;
            let body = table.get(16..16usize.checked_add(count.checked_mul(12)?)?)?;
            spend(work, count)?;
            let ranges = body.as_chunks::<12>().0.iter().filter_map(|group| {
                let (first, last, glyph) = (be32(group, 0)?, be32(group, 4)?, be32(group, 8)?);
                let first = first.checked_add(u32::from(glyph == 0))?;
                (first <= last).then_some((first, last))
            });
            Some(ranges.collect())
        }
        4 => ranges_4(cmap.get(at..at + usize::from(be16(cmap, at + 2)?))?, work),
        _ => None,
    }
}

fn ranges_4(table: &[u8], work: &mut usize) -> Option<Vec<(u32, u32)>> {
    let segments = usize::from(be16(table, 6)? / 2);
    let (ends, starts, deltas, offsets) =
        (14, 16 + 2 * segments, 16 + 4 * segments, 16 + 6 * segments);
    let glyph_start = offsets + 2 * segments;
    table.get(..glyph_start)?;
    let mut ranges = Vec::with_capacity(segments);
    let mut next = 0;
    for segment in 0..segments {
        spend(work, 1)?;
        let at = 2 * segment;
        let first = be16(table, starts + at)?;
        let last = be16(table, ends + at)?;
        if first == 0xffff && last == 0xffff {
            break; // terminator
        }
        if first > last || u32::from(first) < next {
            return None;
        }
        next = u32::from(last) + 1;
        let delta = be16(table, deltas + at)?;
        let offset = usize::from(be16(table, offsets + at)?);
        if offset == 0 {
            let missing = 0u16.wrapping_sub(delta);
            if !(first..=last).contains(&missing) {
                ranges.push((u32::from(first), u32::from(last)));
            } else {
                if first < missing {
                    ranges.push((u32::from(first), u32::from(missing - 1)));
                }
                if missing < last {
                    ranges.push((u32::from(missing) + 1, u32::from(last)));
                }
            }
            continue;
        }
        // Offset is relative to its own word. Glyph zero means missing even with a nonzero delta.
        let start = offsets + at + offset;
        if start < glyph_start {
            return None;
        }
        let count = usize::from(last - first) + 1;
        let glyphs = table.get(start..start + 2 * count)?.as_chunks::<2>().0;
        spend(work, count)?;
        for (code, glyph) in (first..=last).zip(glyphs) {
            let glyph = u16::from_be_bytes(*glyph);
            if glyph != 0 && glyph.wrapping_add(delta) != 0 {
                ranges.push((u32::from(code), u32::from(code)));
            }
        }
    }
    Some(ranges)
}

#[cfg(test)]
#[path = "sample_tests.rs"]
pub(crate) mod tests;
