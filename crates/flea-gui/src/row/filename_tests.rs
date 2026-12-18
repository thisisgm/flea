use super::*;
use unicode_bidi::BidiInfo;

pub(crate) const REPROS: [&str; 3] = [
    concat!(
        "\u{643}\u{64a}\u{641} \u{64a}\u{639}\u{645}\u{644} \u{647}\u{630}\u{627} ",
        "\u{627}\u{644}\u{628}\u{631}\u{646}\u{627}\u{645}\u{62c}\u{61f}.mkv",
    ),
    concat!(
        "\u{634}\u{631}\u{62d} \u{62a}\u{641}\u{635}\u{64a}\u{644}\u{64a} ",
        "\u{644}\u{637}\u{631}\u{64a}\u{642}\u{629} \u{639}\u{631}\u{636} ",
        "\u{627}\u{644}\u{646}\u{635}\u{648}\u{635} ",
        "\u{627}\u{644}\u{639}\u{631}\u{628}\u{64a}\u{629} ",
        "\u{627}\u{644}\u{637}\u{648}\u{64a}\u{644}\u{629} \u{641}\u{64a} ",
        "\u{645}\u{62f}\u{64a}\u{631} ",
        "\u{627}\u{644}\u{645}\u{644}\u{641}\u{627}\u{62a}.mkv",
    ),
    concat!(
        "\u{645}\u{62b}\u{627}\u{644} \u{633}\u{631}\u{64a}\u{639} ",
        "\u{644}\u{644}\u{62a}\u{62c}\u{631}\u{628}\u{629} ",
        "#\u{627}\u{62e}\u{62a}\u{628}\u{627}\u{631}_\u{627}\u{644}\u{646}\u{635}!.webm",
    ),
];

#[test]
fn issue_719_isolates_only_real_rtl_extensions() {
    for name in REPROS {
        assert!(is_rtl(name));
        let suffix = extension(name).unwrap();
        let (stem, _) = name.split_at(name.len() - suffix.len());
        let label = isolated(name);
        assert_eq!(label, format!("{stem}{LTR_ISOLATE}{suffix}{POP_ISOLATE}"));
        let bidi = BidiInfo::new(&label, None);
        let paragraph = &bidi.paragraphs[0];
        let visual = bidi.reorder_line(paragraph, paragraph.range.clone());
        assert!(visual.contains(suffix), "{visual:?}");
    }

    for name in [".env", "report.pdf", "foo.tar.gz", "foo."] {
        assert!(matches!(isolated(name), Cow::Borrowed(text) if text.as_ptr() == name.as_ptr()));
    }
    for name in [".env", "\u{627}.", "\u{627}.\u{62c}"] {
        assert_eq!(extension(name), None);
        assert_eq!(isolated(name), name);
    }
    assert_eq!(extension("\u{627}.tar.gz"), Some(".gz"));
    assert_eq!(extension("\u{627}.7z"), Some(".7z"));
    for name in ["12 #\u{5d0}.txt", "\u{712}.txt", "\u{78c}.txt"] {
        assert!(is_rtl(name), "{name:?}");
    }
    assert!(!is_rtl("a \u{627}.txt"));
}

#[test]
fn issue_719_single_line_elision_keeps_the_suffix_and_match_mapping() {
    for name in REPROS {
        let suffix = extension(name).unwrap();
        let label = middle_elide(name, suffix.len() + 2, true);
        assert!(label.ends_with(suffix));
        assert!(label.contains('\u{2026}'));
        let (shown, offsets) = display(&label, true);
        let at = label.len() - suffix.len();
        let (start, end) = offsets.span((at, label.len()));
        assert_eq!(&shown[start..end], suffix);
        assert!(!name.contains(['\u{200f}', '\u{2066}', '\u{2069}']));
    }
}

pub(crate) fn glyph_x(line: &LineLayout, byte: usize) -> Pixels {
    line.runs
        .iter()
        .flat_map(|run| run.glyphs.iter())
        .find(|glyph| glyph.index == byte)
        .unwrap_or_else(|| panic!("missing glyph for byte {byte}"))
        .position
        .x
}

pub(crate) fn assert_extension(line: &LineLayout, logical: &str, suffix: &str) {
    let (_, indices) = display_with_suffix(logical, true, Some(suffix));
    let dot = logical.len() - suffix.len();
    let (byte, end) = indices.span((dot, logical.len()));
    assert_eq!(line.len, end + POP_ISOLATE.len());
    assert!(glyph_x(line, byte) < glyph_x(line, byte + 1));
}

#[test]
fn issue_719_link_decoration_keeps_suffixes_and_projects_match_bytes() {
    let logical = "\u{627}.mkv -> \u{628}.webm";
    let (shown, indices) = display_link(logical, true, true);
    assert_eq!(
        shown,
        "\u{627}\u{2066}.mkv\u{2069} -> \u{628}\u{2066}.webm\u{2069}"
    );
    for part in [".mkv", " -> ", ".webm"] {
        let at = logical.find(part).unwrap();
        let (start, end) = indices.span((at, at + part.len()));
        assert_eq!(&shown[start..end], part);
        assert_eq!(indices.source(start, logical.len()), at);
    }
}
