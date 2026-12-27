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
    key.pointer = Some(Pointer { button, x: 60, y: 12, released: false, motion: false });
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
    let fixture = crate::backend::testdir::TestDir::new("quicklook-info-ar");
    for path in ["catalog/ar", "omarchy/default/i18n"] {
        std::fs::create_dir_all(fixture.join(path)).unwrap();
    }
    fixture.file("omarchy/default/i18n/locales.json", include_str!("../i18n/fixtures/locales.json"));
    fixture.file(
        "catalog/ar/flea.json",
        r#"{"preview.fact.size":"الحجم","preview.fact.modified":"تاريخ التعديل","preview.fact.kind":"النوع"}"#,
    );
    let catalog = flea::i18n::I18n::load(flea::i18n::Paths {
        omarchy: fixture.join("omarchy"),
        language_file: fixture.file("language", "ar\n"),
        catalogs: vec![fixture.join("catalog")],
    });
    assert!(catalog.locale().right_to_left);
    let size = catalog.locale().format_size(row.size as u64);
    let date = catalog.locale().format_date(row.modified).unwrap();
    m.preview_state.i18n = catalog;
    let theme = Theme::from_text("");
    let card = look::card(&m, &theme, 130);
    assert!(card.contains(&format!("\u{2066}{size}\u{2069}")), "{card}");
    assert!(card.contains(&format!("\u{2066}{date}\u{2069}")), "{card}");
    assert!(card.contains("\u{2068}ملف TXT\u{2069}"), "{card}");
    assert!(card.contains(&format!("{}─", theme.rule)));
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
