use super::*;
use crate::tui::{
    actions, input::{Key as Input, Pointer, WHEEL_DOWN, WHEEL_UP}, keymap::Map,
    look, render::frame_tests::plain, theme::Theme,
};

fn press(m: &mut Model, wire: &mut Wire, key: Input) {
    actions::key(m, &key, &Map::load(), wire).unwrap();
    crate::tui::layout::prepare(m);
}

#[test]
fn round2_terminal_info_keeps_line_and_wheel_scroll_on_the_same_file() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = model();
    m.quicklook = true;
    m.preview_body = (1..=1000).map(|n| format!("line {n}\n")).collect();
    crate::tui::layout::prepare(&mut m);
    press(&mut m, &mut wire, Input::character('i', ""));
    let cursor = m.cursor;
    for (key, expected) in [
        (Input::named("Down", ""), 1),
        (Input::character('j', ""), 2),
        (Input::named("Up", ""), 1),
        (Input::character('k', ""), 0),
        (wheel(WHEEL_DOWN), 1),
        (wheel(WHEEL_UP), 0),
    ] {
        press(&mut m, &mut wire, key);
        assert_eq!((m.cursor, m.preview_scroll), (cursor, expected));
    }
    press(&mut m, &mut wire, Input::named("Right", ""));
    assert_eq!(m.cursor, cursor + 1);
    wire::finish(wire, reader);
}

fn wheel(button: u32) -> Input {
    let mut key = Input::named("", "");
    key.pointer = Some(Pointer { button, x: 60, y: 8, released: false, motion: false });
    key
}

#[test]
fn round2_terminal_info_preserves_short_video_geometry_and_controls_across_both_toggles() {
    let (mut wire, reader) = wire::echo_wire();
    let mut m = shown("video-mp4", "clip.mp4");
    m.height = crate::tui::render::body_height(16);
    m.quicklook = true;
    m.capabilities.graphics = Protocol::Kitty;
    m.preview_state.cell = Some((8, 16));
    m.media_probe = Some((1920, 1080, 10_000));
    let place = picture::place(&m);
    let geometry = (place.cells.0, place.cells.1, place.left, place.top);
    let size = (130, 16);
    let mut player = media::Player::resting(
        &m.preview_path, Protocol::Kitty, true, geometry, size, (geometry.0 * 8, geometry.1 * 16),
    );
    player.force_starting_for_test();
    player.control = 1;
    m.player = Some(player);
    let (mut graphics, mut seen, mut frame) = (Graphics::new(), Shown::default(), String::new());
    graphics.protocol = Protocol::Kitty;
    for shown in [false, true, false] {
        if m.quicklook_info != shown {
            press(&mut m, &mut wire, Input::character('i', ""));
        }
        step(&mut m, &mut graphics, &mut seen, &mut wire, size, false, &mut frame).unwrap();
        assert_eq!(m.player.as_ref().map(|p| (p.geometry, p.control)), Some((geometry, 1)));
        assert!(m.playback.is_none() && m.preview_failed.is_none());
    }
    wire::finish(wire, reader);
}

#[test]
fn round2_terminal_info_leaves_the_picture_and_pdf_decode_rects_unchanged() {
    for (icon, name) in [("image-png", "photo.png"), ("application-pdf", "paper.pdf")] {
        let mut m = shown(icon, name);
        m.quicklook = true;
        m.capabilities.graphics = Protocol::Kitty;
        m.preview_state.cell = Some((8, 16));
        m.media_probe = Some((640, 1200, 0));
        let off = picture::place(&m);
        m.quicklook_info = true;
        let on = picture::place(&m);
        assert_eq!((on.cells, on.room, on.left, on.top), (off.cells, off.room, off.left, off.top), "{icon}");
    }
}

#[test]
fn round2_terminal_info_reads_only_the_current_office_or_pdf_source() {
    let theme = Theme::from_text("");
    for (icon, name, target) in [
        ("x-office-document", "paper.docx", ""),
        ("application-pdf", "paper.pdf", "actual.pdf"),
    ] {
        let mut m = shown(icon, name);
        m.quicklook = true;
        m.quicklook_info = true;
        m.rows.get_mut(&m.cursor).unwrap().link = target.into();
        let drawn = m.path.join(if target.is_empty() { "converted.pdf" } else { target });
        let mut pdf = pdf::Pdf::new(drawn, Protocol::None, 80, 20, (0, 0), "#101315", false);
        pdf.source = pane_state::content(&m).unwrap();
        pdf.pages = 2;
        m.pdf = Some(pdf);
        let card = |m: &Model| plain(&look::card(m, &theme, 130));
        assert!(card(&m).contains("Pages  2"), "{name}");
        let pdf = m.pdf.as_mut().unwrap();
        pdf.first = Some(30);
        pdf.pages = 30;
        assert!(card(&m).contains("Pages  30+"), "{name}");
        m.pdf.as_mut().unwrap().source = m.path.join("stale.pdf");
        assert!(!card(&m).contains("Pages  "), "{name}");
    }
}

#[test]
fn round2_terminal_info_reports_upright_photo_pixels_and_leaves_video_pixels_alone() {
    let theme = Theme::from_text("");
    for (icon, name, orient, expected) in [
        ("image-jpeg", "photo.jpg", 6, "3,000 × 4,000"),
        ("image-jpeg", "photo.jpg", 1, "4,000 × 3,000"),
        ("video-mp4", "clip.mp4", 6, "4,000 × 3,000"),
    ] {
        let mut m = shown(icon, name);
        m.quicklook = true;
        m.quicklook_info = true;
        m.media_probe = Some((4000, 3000, 0));
        m.preview_state.orientation = orient;
        let card = plain(&look::card(&m, &theme, 130));
        assert_eq!(card.matches(expected).count(), 2, "{name}: {card}");
    }
}

#[test]
fn round2_terminal_info_uses_lri_for_numbers_and_fsi_for_kind() {
    let mut m = shown("text-plain", "notes.txt");
    m.quicklook = true;
    m.quicklook_info = true;
    let row = m.rows.get_mut(&m.cursor).unwrap();
    row.modified = 1_700_000_000;
    row.kind = "ملف TXT".into();
    let (_fixture, catalog) = info_catalog(
        "ar",
        r#"{"preview.fact.size":"الحجم","preview.fact.modified":"تاريخ التعديل","preview.fact.kind":"النوع"}"#,
    );
    assert!(catalog.locale().right_to_left);
    let size = catalog.locale().format_size(row.size as u64);
    let date = catalog.locale().format_date(row.modified).unwrap();
    m.preview_state.i18n = catalog;
    let theme = Theme::from_text("");
    let card = look::card(&m, &theme, 130);
    assert!(card.contains(&format!("\u{2066}{size}\u{2069}")), "{card}");
    assert!(card.contains(&format!("\u{2066}{date}\u{2069}")), "{card}");
    assert!(card.contains("\u{2068}ملف TXT\u{2069}"), "{card}");
    assert!(card.contains(&format!(" {}│ ", theme.rule)), "{card}");
}

#[test]
fn round2_terminal_info_uses_the_listed_folder_size() {
    let mut m = model();
    m.quicklook = true;
    m.quicklook_info = true;
    m.cursor = 0;
    let row = m.rows.get_mut(&0).unwrap();
    row.size = 4096;
    let card = plain(&look::card(&m, &Theme::from_text(""), 130));
    assert!(card.contains("Size  462 B"), "{card}");
}

fn round3_text_model(height: usize, lines: usize) -> Model {
    let mut m = model();
    m.height = crate::tui::render::body_height(height);
    m.quicklook = true;
    m.rows.get_mut(&m.cursor).unwrap().modified = 1_700_000_000;
    m.preview_body = (1..=lines).map(|n| format!("sample {n}\n")).collect();
    crate::tui::layout::prepare(&mut m);
    m
}

fn shown_line_numbers(m: &Model, theme: &Theme, height: usize) -> Vec<usize> {
    use crate::tui::render::frame_tests::grid;
    let card = look::card(m, theme, m.columns);
    grid(&card, m.columns, height)
        .iter()
        .filter_map(|line| {
            let (_, text) = line.split_once("sample ")?;
            text.split_whitespace().next()?.parse().ok()
        })
        .collect()
}

fn round3_text_paging(height: usize, page: usize) {
    let (mut wire, reader) = wire::echo_wire();
    let theme = Theme::from_text("");
    let mut m = round3_text_model(height, 100);
    let cursor = m.cursor;
    let original = look::card(&m, &theme, m.columns);
    let shown = |m: &Model| shown_line_numbers(m, &theme, height);
    let numbers = |first| (first..first + page).collect::<Vec<_>>();
    assert_eq!(shown(&m), numbers(1));
    press(&mut m, &mut wire, Input::character('i', ""));
    assert!(plain(&look::card(&m, &theme, m.columns)).contains("Plain text document"));
    assert_eq!(shown(&m), numbers(1), "line one and the whole first page remain visible");
    press(&mut m, &mut wire, Input::named("PageDown", ""));
    assert_eq!(shown(&m), numbers(page + 1), "Page Down skips no lines");
    press(&mut m, &mut wire, wheel(WHEEL_DOWN));
    assert_eq!(shown(&m), numbers(page + 2), "wheel scrolls one visible line");
    press(&mut m, &mut wire, wheel(WHEEL_UP));
    assert_eq!(shown(&m), numbers(page + 1), "wheel scrolls back one line");
    press(&mut m, &mut wire, Input::named("Home", ""));
    assert_eq!(shown(&m), numbers(1), "Home shows line one");
    assert_eq!(m.cursor, cursor);
    press(&mut m, &mut wire, Input::character('i', ""));
    assert_eq!(look::card(&m, &theme, m.columns), original, "i restores the exact frame");
    wire::finish(wire, reader);
}

#[test]
fn round3_info_preserves_every_text_row_at_130x13() {
    round3_text_paging(13, 4);
}

#[test]
fn round3_info_preserves_every_text_row_at_130x31() {
    round3_text_paging(31, 22);
}

#[test]
fn round3_info_keeps_all_four_lines_of_a_short_text_file() {
    let (mut wire, reader) = wire::echo_wire();
    let theme = Theme::from_text("");
    for height in [13, 31] {
        let mut m = round3_text_model(height, 4);
        let original = look::card(&m, &theme, m.columns);
        press(&mut m, &mut wire, Input::character('i', ""));
        assert_eq!(shown_line_numbers(&m, &theme, height), [1, 2, 3, 4], "short text at 130x{height}");
        press(&mut m, &mut wire, Input::character('i', ""));
        assert_eq!(look::card(&m, &theme, m.columns), original);
    }
    wire::finish(wire, reader);
}

fn narrow_info_facts(language: &str, catalog_text: &str, rtl: bool) {
    use crate::tui::{
        cells::{ellipsis, text_width},
        layout::BODY_ROW,
        render::{cards::corners, frame_tests::grid},
    };
    let (mut wire, reader) = wire::echo_wire();
    let theme = Theme::from_text("");
    let (_fixture, catalog) = info_catalog(language, catalog_text);
    assert_eq!(catalog.locale().right_to_left, rtl);
    let mut m = round3_text_model(31, 100);
    m.columns = 52;
    let row = m.rows.get_mut(&m.cursor).unwrap();
    row.size = 462;
    row.kind = "Plain text document".into();
    let size = catalog.locale().format_size(row.size as u64);
    let date = catalog.locale().format_date(row.modified).unwrap();
    assert_eq!(text_width(&date), 16);
    let modified = catalog.tr("preview.fact.modified");
    assert_eq!(text_width(&modified), if language == "en" { 8 } else { 13 });
    let area_width = look::area(m.columns, m.height).width();
    let label = plain(&ellipsis(
        &modified, text_width(&modified).min(area_width - 2 - text_width(&date)),
    ));
    m.preview_state.i18n = catalog;
    press(&mut m, &mut wire, Input::character('i', ""));
    let card = look::card(&m, &theme, m.columns);
    let rows = grid(&card, 52, 31);
    let (size_row, date_row) = (&rows[BODY_ROW + 1], &rows[BODY_ROW + 2]);
    let expected_date = if rtl { format!("{date}  {label}") } else { format!("{label}  {date}") };
    assert!(size_row.contains(&size), "{language}: the full size must fit: {size_row}");
    assert!(date_row.contains(&expected_date), "{language}: {date_row} vs {expected_date}");
    if rtl {
        for value in [&size, &date] {
            assert!(card.contains(&format!("\u{2066}{value}\u{2069}")), "{language}: {value}");
        }
        assert!(card.contains(&format!("\u{2068}{label}\u{2069}")), "{language}: {label}");
    } else {
        assert!(!card.contains(['\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}']), "{language}");
    }
    let borders = &rows[BODY_ROW - 1..BODY_ROW - 1 + m.height];
    let [tl, tr, bl, br] = corners(&m);
    assert_eq!(borders[0].trim(), format!("{tl}{}{tr}", "─".repeat(32)));
    assert_eq!(borders[m.height - 1].trim(), format!("{bl}{}{br}", "─".repeat(32)));
    for inner in &borders[1..m.height - 1] {
        assert_eq!(inner.chars().nth(9), Some('│'), "{inner}");
        assert_eq!(inner.chars().nth(42), Some('│'), "{inner}");
    }
    assert_eq!(shown_line_numbers(&m, &theme, 31), (1..=22).collect::<Vec<_>>());
    press(&mut m, &mut wire, Input::named("PageDown", ""));
    assert_eq!(shown_line_numbers(&m, &theme, 31), (23..=44).collect::<Vec<_>>());
    wire::finish(wire, reader);
}

#[test]
fn round4_info_preserves_size_and_date_at_52x31() {
    narrow_info_facts("en", include_str!("../../i18n/en/flea.json"), false);
}

#[test]
fn round5_polish_info_preserves_size_and_date_at_52x31() {
    narrow_info_facts("pl", include_str!("../../i18n/pl/flea.json"), false);
}

#[test]
fn round5_arabic_info_preserves_size_and_date_at_52x31() {
    narrow_info_facts("ar", include_str!("../../i18n/ar/flea.json"), true);
}
fn info_catalog(language: &str, catalog_text: &str) -> (crate::backend::testdir::TestDir, flea::i18n::I18n) {
    let fixture = crate::backend::testdir::TestDir::new("quicklook-info-catalog");
    std::fs::create_dir_all(fixture.join("omarchy/default/i18n")).unwrap();
    fixture.file("omarchy/default/i18n/locales.json", include_str!("../i18n/fixtures/locales.json"));
    let dir = format!("catalog/{language}");
    fixture.dir(&dir);
    fixture.file(&format!("{dir}/flea.json"), catalog_text);
    let catalog = flea::i18n::I18n::load(flea::i18n::Paths {
        omarchy: fixture.join("omarchy"),
        language_file: fixture.file("language", language),
        catalogs: vec![fixture.join("catalog")],
    });
    (fixture, catalog)
}
fn round6_model(catalog: flea::i18n::I18n, columns: usize) -> Model {
    let mut m = round3_text_model(31, 100);
    let kind = catalog.tr("mime.plain");
    (m.columns, m.quicklook_info, m.preview_state.i18n) = (columns, true, catalog);
    let row = m.rows.get_mut(&m.cursor).unwrap();
    (row.size, row.kind) = (462, kind);
    m
}

fn round6_rows(m: &Model, columns: usize) -> Vec<String> {
    use crate::tui::{layout::BODY_ROW, render::frame_tests::grid};
    let lines = grid(&look::card(m, &Theme::from_text(""), columns), columns, 31);
    let trim = |line: &String| line.trim_matches(|c| matches!(c, ' ' | '│')).to_string();
    lines[BODY_ROW + 1..BODY_ROW + 3].iter().map(trim).collect()
}

#[test]
fn round6_english_info_keeps_kind_label_at_52_60_and_72_columns() {
    let (_fixture, catalog) = info_catalog("en", include_str!("../../i18n/en/flea.json"));
    let size = catalog.locale().format_size(462);
    let date = catalog.locale().format_date(1_700_000_000).unwrap();
    for columns in [52, 60, 72] {
        let rows = round6_rows(&round6_model(catalog.clone(), columns), columns);
        assert!(rows[0].starts_with("Size") && rows[0].contains(&size), "en {columns} size: {}", rows[0]);
        assert!(rows[0].contains("Kind  Plain"), "en {columns} kind label: {}", rows[0]);
        assert!(rows[1].contains("Modified") && rows[1].contains(&date), "en {columns} date: {}", rows[1]);
    }
}

#[test]
fn round6_polish_info_keeps_kind_label_at_80_columns() {
    let (_fixture, catalog) = info_catalog("pl", include_str!("../../i18n/pl/flea.json"));
    let size = catalog.locale().format_size(462);
    let date = catalog.locale().format_date(1_700_000_000).unwrap();
    let mut m = round6_model(catalog, 80);
    m.rows.get_mut(&m.cursor).unwrap().kind = "Zwykły dokument tekstowy".into();
    let rows = round6_rows(&m, 80);
    assert!(rows[0].starts_with("Rozmiar") && rows[0].contains(&size), "pl 80 size: {}", rows[0]);
    assert!(rows[0].contains("Rodzaj  Zwykły dokument tekstowy"), "pl 80 kind: {}", rows[0]);
    assert!(rows[1].contains("Zmodyfikowano") && rows[1].contains(&date), "pl 80 date: {}", rows[1]);
}

#[test]
fn round6_narrow_info_omits_details_that_cannot_fit_cleanly() {
    let (_fixture, catalog) = info_catalog("en", include_str!("../../i18n/en/flea.json"));
    let text = round6_rows(&round6_model(catalog.clone(), 45), 45);
    assert!(text[0].contains("Size") && text[0].contains("462 B"), "text 45 size: {}", text[0]);
    assert!(!text[0].contains("Kind") && !text[0].contains('…'), "text 45 omitted: {}", text[0]);
    let mut m = shown("image-png", "photo.png");
    (m.quicklook, m.quicklook_info, m.columns) = (true, true, 52);
    m.height = crate::tui::render::body_height(31);
    m.preview_state.i18n = catalog.clone();
    let row = m.rows.get_mut(&m.cursor).unwrap();
    (row.size, row.modified) = (462, 1_700_000_000);
    m.media_probe = Some((1120, 1440, 0));
    let expected = catalog.locale().format_size(462);
    let pixels = round6_rows(&m, 52);
    assert!(pixels[0].contains("Size") && pixels[0].contains(&expected), "pixels 52 size: {}", pixels[0]);
    assert!(!pixels[0].contains("Pixels") && !pixels[0].contains('…'), "pixels 52 omitted: {}", pixels[0]);
}

#[test]
fn round7_wide_kind_omits_when_first_char_and_ellipsis_do_not_fit() {
    for (lang, text, first, narrow, fits) in [
        ("zh-CN", include_str!("../../i18n/zh-CN/flea.json"), "纯", 46, 47),
        ("ja", include_str!("../../i18n/ja/flea.json"), "プ", 48, 49),
    ] {
        let (_fixture, catalog) = info_catalog(lang, text);
        let omitted = round6_rows(&round6_model(catalog.clone(), narrow), narrow).remove(0);
        assert!(!omitted.contains(['│', '…']), "{lang} {narrow}: {omitted}");
        let got = round6_rows(&round6_model(catalog, fits), fits).remove(0);
        assert!(got.contains(first) && got.contains('…') && !got.contains("  …"), "{fits}: {got}");
    }
}
#[path = "stage_info_r8_tests.rs"]
mod r8;
