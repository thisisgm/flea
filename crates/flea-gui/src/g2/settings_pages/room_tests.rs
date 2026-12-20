//! I50-26: a control row's value and caption yield to the label's longest unbreakable piece.
use super::draw::Line;
use super::geometry::{control_room, Scale, LABEL_LINES, VALUE_SHARE};
use super::seams::{Facts, MemoryStore};
use super::wrap::unbroken;
use super::{panel::Panel, view::SettingsView};
use flea::ui_logic_settings_pages::search::Run;
use flea::ui_logic_settings_pages::{
    pages::SECTIONS,
    rows::{Kind, Row},
    Text,
};

// A pane narrow enough that the value's whole share would reach into the label's word.
const PANE: f32 = 300.;

/// Eight pixels a character, for data text only.
fn width(text: &Text) -> f32 {
    match text {
        Text::Data(value) => value.chars().count() as f32 * 8.,
        _ => 0.,
    }
}

fn action(value: &str) -> Row {
    Row {
        kind: Kind::Action,
        label: Text::data("Spalten"),
        value: Text::data(value),
        ..Row::default()
    }
}

#[test]
fn a_shown_columns_grip_comes_out_of_its_labels_room() {
    let s = Scale::default();
    let column = |on: bool| Row {
        kind: Kind::Check,
        id: "column:size".into(),
        label: Text::data("Size"),
        on,
        ..Row::default()
    };
    let shown = control_room(&column(true), false, PANE, s, 0., width, width);
    let hidden = control_room(&column(false), false, PANE, s, 0., width, width);
    let grip = s.even(super::geometry::GRIP_W) + s.of(super::geometry::GAP);
    assert!(
        (hidden.label - shown.label - grip).abs() < 0.01,
        "{shown:?} against {hidden:?}"
    );
}

#[test]
fn i50_fit_room_value_yields_to_the_longest_word() {
    let s = Scale::default();
    let word = width(&Text::data("Spalten"));
    // A value as wide as its whole share would leave the label less than its one word.
    let long = action(&"x".repeat(60));
    assert!(control_room(&long, false, PANE, s, 0., width, width).label < word);
    let room = control_room(&long, false, PANE, s, word, width, width);
    assert!(room.label >= word, "{room:?} cuts the word {word}px");
    assert!(room.value < width(&long.value).min(PANE * VALUE_SHARE));
    // A short value keeps its whole width, and the label takes the rest.
    let short = action("Name");
    let room = control_room(&short, false, PANE, s, word, width, width);
    assert!(room.value >= width(&short.value));
    assert!(room.label > word);
    // A caption yields the same way.
    let captioned = Row {
        caption: Text::data("y".repeat(60)),
        ..action("Name")
    };
    let room = control_room(&captioned, false, PANE, s, word, width, width);
    assert!(room.label >= word, "{room:?} cuts the word {word}px");
}

#[test]
fn i50_fit_room_pieces_keep_words_whole() {
    // GPUI can wrap after a hyphen, and Greek and Arabic words stay whole.
    assert_eq!(
        unbroken("E-Mail-Adresse anzeigen"),
        ["E-", "Mail-", "Adresse", "anzeigen"]
    );
    assert_eq!(
        unbroken("\u{3a0}\u{3c1}\u{3bf}\u{3b2}\u{3bf}\u{3bb}\u{3ae}"),
        ["\u{3a0}\u{3c1}\u{3bf}\u{3b2}\u{3bf}\u{3bb}\u{3ae}"]
    );
    assert_eq!(
        unbroken(
            "\u{627}\u{644}\u{639}\u{631}\u{636} \u{627}\u{644}\u{645}\u{644}\u{641}\u{627}\u{62a}"
        )
        .len(),
        2
    );
    // Kana and Han can wrap at ideographs. Small kana and paired punctuation stay attached.
    assert_eq!(
        unbroken("\u{30d7}\u{30ec}\u{30d3}\u{30e5}\u{30fc} Git"),
        ["\u{30d7}", "\u{30ec}", "\u{30d3}\u{30e5}\u{30fc}", "Git"]
    );
    assert_eq!(
        unbroken("\u{8868}\u{793a}Git"),
        ["\u{8868}", "\u{793a}", "Git"]
    );
    assert_eq!(
        unbroken("\u{8bbe}\u{7f6e}\u{ff08}\u{9ad8}\u{7ea7}\u{ff09}"),
        [
            "\u{8bbe}",
            "\u{7f6e}",
            "\u{ff08}\u{9ad8}",
            "\u{7ea7}\u{ff09}"
        ]
    );
    // The room reserves these punctuation pieces and keeps a no-break space inside the word.
    assert_eq!(unbroken("Datei (neu)! c/d"), ["Datei", "(neu)!", "c/", "d"]);
    assert_eq!(unbroken("\u{201e}Neu\u{201c}"), ["\u{201e}Neu\u{201c}"]);
    // These marks stay inside the piece used to reserve label room.
    for mark in "\u{2019}\u{2018}\u{201d}\u{bb}\u{2011}\u{202f}".chars() {
        let word = format!("l{mark}cran");
        assert_eq!(unbroken(&word), [word.as_str()], "{mark:?}");
    }
    assert_eq!(
        unbroken("aper\u{e7}u\u{a0}complet"),
        ["aper\u{e7}u\u{a0}complet"]
    );
    assert_eq!(unbroken("Ende\u{2026}weiter"), ["Ende\u{2026}", "weiter"]);
    assert_eq!(unbroken("a\u{22ef}b"), ["a\u{22ef}", "b"]);
    assert_eq!(unbroken("5-7 3/4"), ["5-7", "3/4"]);
    assert_eq!(
        unbroken("Sync \u{2066}Git\u{2069} status"),
        ["Sync", "Git", "status"]
    );
    assert!(unbroken("  ").is_empty());
}

#[test]
fn i50_fit_room_bold_run_is_the_lifted_hits() {
    let row = action("Name");
    let run = Some(Run {
        start: 1,
        length: 2,
    });
    assert_eq!(
        Line::result(&row, run, Some(0), true).bold_run(),
        Some((1, 2))
    );
    assert_eq!(Line::result(&row, run, Some(1), false).bold_run(), None);
    assert_eq!(Line::result(&row, None, Some(2), true).bold_run(), None);
}

#[test]
fn i50_fit_room_gpui_breaks_only_between_pieces() {
    let mut app = gpui::TestAppContext::build_with_text_system(
        gpui::TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![std::borrow::Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap()
    });
    let (view, cx) = app.add_window_view(|_, cx| {
        let mut view = SettingsView::new(super::tests::panel("{}"), cx);
        view.typeface = view.typeface.at_base(14);
        view.typeface.font = gpui::font("JetBrains Mono");
        view
    });
    let roster = flea::jsondoc::parse(include_str!(
        "../../../../../src/i18n/fixtures/locales.json"
    ))
    .unwrap();
    let locales = roster.as_object().unwrap();
    assert_eq!(locales.len(), 50);

    let mut breaks = 0;
    for (code, _) in locales {
        let catalog = crate::row::fit_tests::catalog(code);
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(flea::jsondoc::Json::Null)),
            Facts::default(),
            catalog,
        );
        let mut labels = std::collections::BTreeSet::new();
        for section in SECTIONS {
            panel.show_section(section.id);
            labels.extend(
                panel
                    .rows
                    .iter()
                    .filter(|row| {
                        matches!(
                            row.kind,
                            Kind::Fact | Kind::Lock | Kind::Check | Kind::Choice | Kind::Action
                        )
                    })
                    .map(|row| row.label.resolve(&panel.catalog))
                    .filter(|label| !label.is_empty()),
            );
        }
        assert!(!labels.is_empty(), "{code}");
        breaks += cx.update(|window, cx| {
            labels
                .iter()
                .map(|label| check_wrap(label, view.read(cx), window))
                .sum::<usize>()
        });
    }

    let probes = [
        "E-Mail-Adresse beim Start anzeigen",
        "Datei (neu)! a:b c/d ...",
        "Datei (neu)! a:b c/d \u{201e}Neu\u{201c} \u{f6}ffnen",
        "\u{8868}\u{793a}Git und mehr",
        "\u{8bbe}\u{7f6e}\u{ff08}\u{9ad8}\u{7ea7}\u{ff09}\u{663e}\u{793a}\u{5168}\u{90e8}\u{6587}\u{4ef6}",
        "l\u{2019}\u{e9}cran d\u{2018}ici\u{201d} \u{ab}mehr\u{bb} Ende\u{2026} a\u{22ef}b E\u{2011}Mail 10\u{202f}km",
    ];
    cx.update(|window, cx| {
        for probe in probes {
            assert!(check_wrap(probe, view.read(cx), window) > 0, "{probe:?}");
        }
    });
    assert!(breaks > 0, "at least one catalog label must wrap");
}

fn check_wrap(label: &str, view: &SettingsView, window: &gpui::Window) -> usize {
    let pieces: Vec<_> = unbroken(label)
        .iter()
        .map(|piece| {
            let start = piece.as_ptr() as usize - label.as_ptr() as usize;
            start..start + piece.len()
        })
        .collect();
    let size = view.typeface.body;
    let run = gpui::TextRun {
        len: label.len(),
        font: gpui::Font {
            weight: gpui::FontWeight::BOLD,
            ..view.typeface.font.clone()
        },
        ..gpui::TextRun::default()
    };
    let shaper = window.text_system();
    let full = f32::from(
        shaper
            .layout_line(label, size, std::slice::from_ref(&run), None)
            .width,
    );
    let longest = view.longest_word(label, window);
    let room = view.label_width(label, window);
    assert!(room >= longest, "{label:?} in {room}px");
    let mut breaks = 0;
    let whole_pixels = (longest.ceil() as usize..=full.ceil() as usize).map(|px| px as f32);
    for width in [room, longest].into_iter().chain(whole_pixels) {
        let lines = shaper
            .shape_text(
                label.into(),
                size,
                std::slice::from_ref(&run),
                Some(gpui::px(width)),
                None,
            )
            .expect("the label shapes");
        let mut rows = 0;
        for line in &lines {
            rows += line.wrap_boundaries().len() + 1;
            for boundary in line.wrap_boundaries() {
                let at =
                    line.unwrapped_layout.runs[boundary.run_ix].glyphs[boundary.glyph_ix].index;
                assert!(
                    pieces.iter().all(|piece| !(piece.start < at && at < piece.end)),
                    "{label:?} breaks inside a piece at byte {at} at {width}px (longest {longest}px, pieces {:?})",
                    unbroken(label)
                );
                breaks += 1;
            }
        }
        if width == room {
            assert!(
                rows <= LABEL_LINES,
                "{label:?} needs {rows} rows in {room}px"
            );
        }
    }
    breaks
}
