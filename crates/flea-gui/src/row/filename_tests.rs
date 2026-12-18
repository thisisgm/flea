use super::*;
use gpui::{LineLayout, Pixels};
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

pub(crate) const DATED_NAME: &str = concat!(
    "\u{627}\u{644}\u{62a}\u{642}\u{631}\u{64a}\u{631} ",
    "\u{627}\u{644}\u{633}\u{646}\u{648}\u{64a} ",
    "\u{644}\u{644}\u{645}\u{634}\u{631}\u{648}\u{639} 2026.mkv",
);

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

pub(crate) const MATCH_NAME: &str = "\u{5d0}\u{5d1}.txt";
pub(crate) const MATCH_QUERY: &str = "\u{5d1}.t";

pub(crate) fn assert_cross_suffix_match(
    normal: &LineLayout,
    bold: &LineLayout,
    washes: &[(Pixels, Pixels)],
    (font, size): (&gpui::Font, Pixels),
    window: &gpui::Window,
) {
    // Shaped logical bytes: Alef, Bet, LRI, dot, t, x, t, PDI.
    let label = "\u{5d0}\u{5d1}\u{2066}.txt\u{2069}";
    let expected = [
        (glyph_x(normal, 7), glyph_x(normal, 9)),
        (glyph_x(normal, 2), glyph_x(normal, 0)),
    ];
    assert_eq!(washes, expected);
    let runs = crate::g2::file_search::run::text_runs(label, Some((2, 9)), true, font);
    let expected = window.text_system().layout_line(label, size, &runs, None);
    let glyphs = |line: &LineLayout| {
        line.runs
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .map(move |glyph| (run.font_id, glyph.index, glyph.id))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(glyphs(bold), glyphs(&expected));
    assert_ne!(
        glyphs(normal),
        glyphs(&expected),
        "the matched letters use a bold face"
    );
}

fn assert_visual_order(logical: &str, shown: &str, indices: Indices, order: &[usize]) {
    let mut cx = crate::list::bench::real_cx();
    let window = cx.add_empty_window();
    window.update(|window, _| {
        let font = gpui::font("monospace");
        let runs = crate::g2::file_search::run::text_runs(shown, None, false, &font);
        let line = window
            .text_system()
            .layout_line(shown, gpui::px(14.), &runs, None);
        let positions: Vec<_> = order
            .iter()
            .map(|&at| {
                let next = at + logical[at..].chars().next().unwrap().len_utf8();
                let (start, end) = indices.span((at, next));
                assert_eq!(indices.source(start, logical.len()), at);
                assert_eq!(&shown[start..end], &logical[at..next]);
                glyph_x(&line, start)
            })
            .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "{positions:?}"
        );
    });
}

#[test]
fn issue_719_rtl_filename_keeps_the_year_with_its_extension_in_visual_order() {
    let name = DATED_NAME;
    let start = name.len() - "2026.mkv".len();
    let (shown, indices) = display(name, true);
    assert_eq!(
        shown,
        format!("{}{LTR_ISOLATE}2026.mkv{POP_ISOLATE}", &name[..start])
    );
    let mut order: Vec<_> = (start..name.len()).collect();
    order.extend([start - 1, start - 3]);
    assert_visual_order(name, &shown, indices, &order);

    for (stem, tail, token) in [
        (
            "\u{62a}\u{642}\u{631}\u{64a}\u{631} ",
            "2026-12.pdf",
            "2026-12.pdf",
        ),
        ("\u{62a} ", "v1.2.mkv", "v1.2.mkv"),
        ("\u{62a} ", "My Movie 2026.mkv", "My Movie 2026.mkv"),
        ("\u{5d0} ", "IMG_2026_01.jpg", "IMG_2026_01.jpg"),
        ("\u{5d0} a12\u{5d1} -", "xy.mkv", "xy.mkv"),
        ("\u{62a} ", "(2026).mkv", "2026).mkv"),
    ] {
        let name = format!("{stem}{tail}");
        assert_eq!(suffix_with_token(&name, extension(&name).unwrap()), token);
        let (shown, indices) = display(&name, true);
        assert!(shown.contains(&format!("{LTR_ISOLATE}{token}{POP_ISOLATE}")));
        let order: Vec<_> = (stem.len()..name.len()).collect();
        assert_visual_order(&name, &shown, indices, &order);
    }
}

#[test]
fn issue_719_link_decoration_keeps_suffixes_and_projects_match_bytes() {
    for (name, target) in [
        ("\u{5d0}.mkv", "b.txt"),
        ("\u{5d0}.mkv", "/tmp/a.txt"),
        ("\u{5d0}.mkv", "\u{5d1}.webm"),
        ("\u{5d0} -> \u{5d1}.mkv", "b.txt"),
    ] {
        let logical = format!("{name}{LINK_ARROW}{target}");
        let projection = Label::new(&logical, Some(name.len()));
        let (shown, indices) = projection.display(&logical);
        let (start, end) = indices.span((name.len(), name.len() + LINK_ARROW.len()));
        assert_eq!(&shown[start..end], LINK_ARROW);
        let mut order: Vec<_> = (name.len() - 4..name.len()).collect();
        if name.contains(LINK_ARROW) {
            order.push(name.len() - 6);
        }
        order.push(0);
        let at = name.len() + LINK_ARROW.len();
        order.push(name.len() + 1);
        if is_rtl(target) {
            order.extend(at + 2..logical.len());
            order.push(at);
        } else {
            order.extend(at..logical.len());
        }
        assert_visual_order(&logical, &shown, indices, &order);
    }
}

#[test]
fn issue_719_narrow_elision_keeps_the_partial_suffix_in_ltr_order() {
    let name = "\u{5d0}\u{5d1}.abcdef";
    let label = middle_elide(name, 5, true);
    assert_eq!(label, "\u{5d0}\u{5d1}.a\u{2026}");
    let (shown, indices) = display_elided(name, &label, true);
    assert_visual_order(&label, &shown, indices, &[4, 5, 6, 2, 0]);
}

#[test]
fn issue_719_rtl_path_component_keeps_its_trailing_slash() {
    let shown = display_path("\u{5d0}.v1/");
    let bidi = BidiInfo::new(&shown, None);
    let paragraph = &bidi.paragraphs[0];
    let visual = bidi.reorder_line(paragraph, paragraph.range.clone());
    assert!(visual.ends_with('/'), "{visual:?}");
    assert!(visual.contains(".v1"), "{visual:?}");
}

#[test]
fn issue_719_link_elision_marks_a_hidden_arrow_and_target() {
    let name = "\u{5d0}\u{5d1}\u{5d2}";
    let text = format!("{name}{LINK_ARROW}b.txt");
    let link = Label::new(&text, Some(name.len()));
    let (label, marked) = link.elide(5, Some((0, name.len())));
    assert_eq!(label, format!("{name}\u{2026}"));
    assert!(super::super::cell_count(&label) <= 5);
    let (drawn, indices) = link.display(&label);
    let (start, end) = indices.span(marked.expect("the name stays marked"));
    assert_eq!(&drawn[start..end], name);
    assert_eq!(indices.source(start, label.len()), 0);
    assert_eq!(indices.source(end, label.len()), name.len());
    assert_visual_order(&label, &drawn, indices, &[6, 4, 2, 0]);
}

#[test]
fn issue_719_display_path_and_controls_strip_bidi_overrides() {
    assert!(matches!(
        strip_bidi_controls("plain.txt"),
        Cow::Borrowed("plain.txt")
    ));
    assert_eq!(strip_bidi_controls("photo\u{202e}gpj.exe"), "photogpj.exe");
    assert_eq!(display_path("photo\u{202e}gpj.exe"), "photogpj.exe");
    assert_eq!(
        display_path("/tmp/photo\u{202e}gpj.exe"),
        "/tmp/photogpj.exe"
    );
    let rtl_link = display_path("/tmp/\u{5d0}\u{202e}.mkv");
    assert!(!rtl_link.contains('\u{202e}'), "{rtl_link:?}");
    assert!(rtl_link.contains(".mkv"), "{rtl_link:?}");
}

#[test]
fn issue_719_caption_strips_bidi_override_controls_for_ltr_and_rtl() {
    use gpui::{div, prelude::*, px, Render, TestAppContext, TestDispatcher};

    struct View(String);
    impl Render for View {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            caption(div().w(px(300.)), self.0.clone())
        }
    }

    let recorder = crate::font_gate::receipt::Recorder::new();
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, recorder.clone());
    for (raw, expected) in [
        ("photo\u{202e}gpj.exe", "photogpj.exe"),
        ("\u{5d0}\u{202e}.mkv", "\u{5d0}\u{2066}.mkv\u{2069}"),
    ] {
        recorder.begin();
        let handle = cx.add_window(|_, _| View(raw.into()));
        cx.update_window(handle.into(), |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        let runs = recorder.finish();
        assert!(!runs.is_empty(), "{raw:?} drew no text");
        assert!(
            runs.iter().all(|run| !run.text.contains('\u{202e}')),
            "{raw:?} leaked RLO into shaped text: {runs:?}"
        );
        assert!(
            runs.iter().any(|run| run.text == expected),
            "{raw:?} did not shape {expected:?}: {runs:?}"
        );
    }
}
