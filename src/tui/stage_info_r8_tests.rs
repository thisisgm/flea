use super::*;

fn missing_date_model(catalog: flea::i18n::I18n, columns: usize) -> Model {
    let mut m = round6_model(catalog, columns);
    m.rows.get_mut(&m.cursor).unwrap().modified = 0;
    m
}

fn cell_at(line: &str, column: usize) -> Option<char> {
    let mut x = 0;
    for c in line.chars() {
        let width = crate::tui::cells::width(c);
        if width == 0 {
            continue;
        }
        if x >= column && x + width > column {
            return Some(c);
        }
        x += width;
    }
    None
}

fn assert_card_borders(m: &Model, columns: usize) {
    use crate::tui::{
        layout::BODY_ROW,
        render::{cards::corners, frame_tests::grid},
    };
    let lines = grid(&look::card(m, &Theme::from_text(""), columns), columns, 31);
    let edges = &lines[BODY_ROW - 1..BODY_ROW - 1 + m.height];
    let [tl, tr, bl, br] = corners(m);
    let margin = look::left(columns) - 1;
    let width = columns - margin * 2;
    assert_eq!(edges[0].trim(), format!("{tl}{}{tr}", "─".repeat(width - 2)));
    assert_eq!(edges[m.height - 1].trim(), format!("{bl}{}{br}", "─".repeat(width - 2)));
    for inner in &edges[1..m.height - 1] {
        assert_eq!(cell_at(inner, margin), Some('│'), "{inner}");
        assert_eq!(cell_at(inner, margin + width - 1), Some('│'), "{inner}");
    }
}

#[test]
fn round8_missing_modified_keeps_kind_label_in_english_and_polish() {
    let (_fixture, en) = info_catalog("en", include_str!("../../i18n/en/flea.json"));
    let m = missing_date_model(en.clone(), 46);
    let rows = round6_rows(&m, 46);
    let card = plain(&look::card(&m, &Theme::from_text(""), 46));
    assert!(rows[0].starts_with("Size") && rows[0].contains(&en.locale().format_size(462)), "en 46 size: {}", rows[0]);
    assert!(rows[1].starts_with("Kind  Plain"), "en 46 kind: {}", rows[1]);
    assert!(!rows[1].starts_with('…'), "en 46 bare label: {}", rows[1]);
    assert!(!card.contains(&en.tr("preview.fact.modified")), "en 46 date: {card:?}");
    assert_card_borders(&m, 46);

    let (_fixture_pl, pl) = info_catalog("pl", include_str!("../../i18n/pl/flea.json"));
    let m = missing_date_model(pl.clone(), 52);
    let rows = round6_rows(&m, 52);
    assert!(rows[0].starts_with("Rozmiar") && rows[0].contains(&pl.locale().format_size(462)), "pl 52 size: {}", rows[0]);
    assert!(rows[1].starts_with("Rodzaj  Zwykły"), "pl 52 kind: {}", rows[1]);
    assert!(!rows[1].starts_with("R…") && !rows[1].starts_with('…'), "pl 52 label: {}", rows[1]);
    assert_card_borders(&m, 52);

    let (_fixture_ar, ar) = info_catalog("ar", include_str!("../../i18n/ar/flea.json"));
    let m = missing_date_model(ar.clone(), 52);
    let rows = round6_rows(&m, 52);
    let size = ar.locale().format_size(462);
    let kind_value = ar.tr("mime.plain");
    let kind_label = ar.tr("preview.fact.kind");
    let size_label = ar.tr("preview.fact.size");
    assert_eq!(rows[0], format!("{size}  {size_label}"), "ar 52 size");
    assert_eq!(rows[1], format!("{kind_value}  {kind_label}"), "ar 52 kind");
    let card = look::card(&m, &Theme::from_text(""), 52);
    assert!(card.contains(&format!("\u{2066}{size}\u{2069}")), "ar 52 size isolate: {card:?}");
    assert!(card.contains(&format!("\u{2068}{kind_value}\u{2069}")), "ar 52 kind value isolate: {card:?}");
    assert!(card.contains(&format!("\u{2068}{kind_label}\u{2069}")), "ar 52 kind label isolate: {card:?}");
    assert_card_borders(&m, 52);
}

#[test]
fn round8_missing_modified_keeps_narrow_and_numeric_details_clean() {
    let (_fixture, zh) = info_catalog("zh-CN", include_str!("../../i18n/zh-CN/flea.json"));
    let m = missing_date_model(zh.clone(), 14);
    let rows = round6_rows(&m, 14);
    assert_eq!(rows[0], zh.locale().format_size(462), "zh narrow size");
    assert_eq!(rows[1], "", "zh narrow omits kind");
    assert!(!rows[0].contains('…') && !rows[1].contains('…'), "zh narrow bare label: {rows:?}");
    assert_card_borders(&m, 14);

    let (_fixture_en, en) = info_catalog("en", include_str!("../../i18n/en/flea.json"));
    let mut wide = shown("image-png", "photo.png");
    (wide.quicklook, wide.quicklook_info, wide.columns) = (true, true, 52);
    wide.height = crate::tui::render::body_height(31);
    wide.preview_state.i18n = en.clone();
    let row = wide.rows.get_mut(&wide.cursor).unwrap();
    (row.size, row.modified) = (462, 0);
    wide.media_probe = Some((1120, 1440, 0));
    let width = en.locale().format_count(1120);
    let height = en.locale().format_count(1440);
    let pixels = en.tr_args("preview.pixels", &[&width, &height]);
    let rows = round6_rows(&wide, 52);
    assert!(rows[0].starts_with("Size") && rows[0].contains(&en.locale().format_size(462)), "pixels 52 size: {}", rows[0]);
    assert_eq!(rows[1], format!("Pixels  {pixels}"), "pixels 52 kind");
    assert_card_borders(&wide, 52);

    wide.columns = 20;
    let rows = round6_rows(&wide, 20);
    assert!(rows[0].starts_with("Size") && rows[0].contains(&en.locale().format_size(462)), "pixels 20 size: {}", rows[0]);
    assert_eq!(rows[1], "", "pixels 20 omits numeric detail");
    assert!(!rows[0].contains('…') && !rows[1].contains('…'), "pixels 20 cuts no number: {rows:?}");
    assert_card_borders(&wide, 20);
}

#[test]
fn round8_cjk_modified_omits_label_that_cannot_fit() {
    let (_fixture, zh) = info_catalog("zh-CN", include_str!("../../i18n/zh-CN/flea.json"));
    let m = round6_model(zh.clone(), 44);
    let date = zh.locale().format_date(1_700_000_000).unwrap();
    let rows = round6_rows(&m, 44);
    assert_eq!(rows[1], date, "zh 44 keeps the full date");
    assert!(!rows[1].contains('…') && !rows[1].contains(&zh.tr("preview.fact.modified")), "zh 44 omits the clipped label: {}", rows[1]);
    assert_card_borders(&m, 44);
}
