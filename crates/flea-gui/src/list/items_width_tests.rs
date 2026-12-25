//! Deterministic layout tests for Flea #533 item-count Size column sizing.
use super::{Column, StoredWidths, SIZE_CHARS, SIZE_ITEMS_MAX_CHARS};
use crate::list::{
    bench::{bench_typeface, english, held, open, real_cx},
    ListState,
};
use crate::row::format::{date_text, Words};
use flea::ui_logic_settings_pages::FolderSize;

fn layout_width(state: &ListState, text: &str, window: &gpui::Window) -> f32 {
    let run = crate::list::row_text::run_of(text.len(), &state.typeface.font);
    f32::from(
        window
            .text_system()
            .layout_line(text, state.typeface.caption, &[run], None)
            .width,
    )
}

#[test]
fn items_mode_fits_four_and_five_digit_counts_at_1280_and_760_without_elision() {
    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let mut state =
                ListState::with_words(bench_typeface(), Words::from_catalog(&english()));
            state.view.folder_size = FolderSize::Items;
            let advance = state.advance(window);
            for width in [1280., 760.] {
                let (_, tokens, layout) = state.layout(width, window);
                assert!(layout.shown(Column::Size), "Size shown at {width}");
                assert!(layout.shown(Column::Date), "Date shown at {width}");
                let observed = state.observed_column_tokens().expect("cached tokens");
                assert_eq!(observed.items_size, tokens.items_size);
                let size_cell = layout.cell(Column::Size).unwrap();
                let budget = (size_cell.width / advance.caption).floor() as usize;
                for label in [
                    "1,234 items",
                    "12,345 items",
                    "99,999 items",
                    ">1,234 items",
                ] {
                    assert_eq!(
                        crate::row::right_elide(label, budget),
                        label,
                        "{label} clipped at {width} (cell {}, budget {budget})",
                        size_cell.width
                    );
                    assert!(
                        layout_width(&state, label, window) <= size_cell.width,
                        "{label} wider than cell {} at {width}",
                        size_cell.width
                    );
                }
            }

            let de = Words::from_catalog(&crate::row::fit_tests::catalog("de"));
            let de_12 = de.items.format(&de.locale, 12);
            let de_12345 = de.items.format(&de.locale, 12_345);
            state.set_words(de);
            let de_advance = state.advance(window);
            for width in [1280., 760.] {
                let (_, _, layout) = state.layout(width, window);
                let size_cell = layout.cell(Column::Size).unwrap();
                let budget = (size_cell.width / de_advance.caption).floor() as usize;
                for label in [&de_12, &de_12345] {
                    assert_eq!(
                        crate::row::right_elide(label, budget),
                        label.as_str(),
                        "de {label} clipped at {width}"
                    );
                    assert!(layout_width(&state, label, window) <= size_cell.width);
                }
            }
        })
        .unwrap();
}

#[test]
fn size_mode_keeps_exact_default_width_and_identical_drop_thresholds() {
    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let mut size_state =
                ListState::with_words(bench_typeface(), Words::from_catalog(&english()));
            size_state.view.folder_size = FolderSize::Size;
            let advance = size_state.advance(window);
            let expected_default = (SIZE_CHARS * advance.small).round();
            assert_eq!(expected_default, 70.);
            let (_, size_tokens, size_layout) = size_state.layout(1280., window);
            assert_eq!(size_tokens.items_size, None);
            assert_eq!(size_tokens.measured[Column::Size.slot()], 70.);
            assert_eq!(size_layout.cell(Column::Size).unwrap().width, 70.);

            let mut items_state =
                ListState::with_words(bench_typeface(), Words::from_catalog(&english()));
            items_state.view.folder_size = FolderSize::Items;
            let (_, items_tokens, _) = items_state.layout(1280., window);
            assert_eq!(
                items_tokens.measured[Column::Size.slot()],
                size_tokens.measured[Column::Size.slot()]
            );
            assert!(items_tokens.items_size.unwrap() > 70.);

            for width in (200..=560).step_by(5) {
                let w = width as f32;
                assert_eq!(
                    size_state.layout(w, window).2.names(),
                    items_state.layout(w, window).2.names(),
                    "column drop mismatch at width {w}"
                );
            }
        })
        .unwrap();
}

#[test]
fn user_stored_size_width_override_is_respected_in_items_mode() {
    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let mut state =
                ListState::with_words(bench_typeface(), Words::from_catalog(&english()));
            state.view.folder_size = FolderSize::Items;
            for override_px in [60_u32, 180_u32] {
                state.view.stored = StoredWidths::default().with(Column::Size, override_px);
                let (_, tokens, layout) = state.layout(1280., window);
                assert_eq!(
                    tokens.wanted(Column::Size, state.view.stored),
                    override_px as f32
                );
                assert_eq!(layout.cell(Column::Size).unwrap().width, override_px as f32);
            }
        })
        .unwrap();
}

#[test]
fn dual_pane_flush_size_keeps_separation_and_long_locale_caps_safely() {
    let mut app = real_cx();
    let window = open(&mut app, held(Vec::new()), 1280., 320.);
    window
        .update(&mut app, |_, window, _| {
            let mut state =
                ListState::with_words(bench_typeface(), Words::from_catalog(&english()));
            state.view.folder_size = FolderSize::Items;
            state.view.dual = true;
            let advance = state.advance(window);
            let (_, tokens, layout) = state.layout(560., window);
            assert!(tokens.flush_size);
            let size_cell = layout.cell(Column::Size).unwrap();
            let date_cell = layout.cell(Column::Date).unwrap();
            assert_eq!(size_cell.right(), date_cell.x);
            let budget = (size_cell.width / advance.caption).floor() as usize;
            assert_eq!(
                crate::row::right_elide("1,234 items", budget),
                "1,234 items"
            );
            let stamp = date_text(1_797_000_000, &state.view.words);
            let stamp_px = layout_width(&state, &stamp, window);
            assert!(
                date_cell.width - stamp_px > 2.,
                "right-aligned date keeps visible gap after flush Size cell"
            );

            // Extreme pseudo-locale catalog string must clamp to cap so Name is never starved.
            let root = std::env::temp_dir().join(format!("flea-items-cap-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let cat_dir = root.join("i18n");
            let omarchy = root.join("omarchy");
            std::fs::create_dir_all(cat_dir.join("de")).unwrap();
            std::fs::create_dir_all(omarchy.join("default/i18n")).unwrap();
            std::fs::copy(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../src/i18n/fixtures/locales.json"),
                omarchy.join("default/i18n/locales.json"),
            )
            .unwrap();
            std::fs::write(
                cat_dir.join("de/flea.json"),
                r#"{"items.count":{"one":"%1 [pseudo_item_expanded_label]","other":"%1 [pseudo_items_very_long_expanded_label_for_cap_test]"}}"#,
            )
            .unwrap();
            let lang_file = root.join("language");
            std::fs::write(&lang_file, "de\n").unwrap();
            let mut cat = flea::i18n::I18n::load(flea::i18n::Paths {
                catalogs: vec![cat_dir],
                omarchy,
                language_file: lang_file,
            });
            assert_eq!(cat.language(), "de");
            cat.mark_paragraphs();
            let extreme = Words::from_catalog(&cat);
            let cap = (SIZE_ITEMS_MAX_CHARS * advance.small).round();
            state.view.dual = false;
            state.set_words(extreme);
            let (_, capped_tokens, capped_layout) = state.layout(760., window);
            let _ = std::fs::remove_dir_all(&root);
            assert_eq!(capped_tokens.items_size, Some(cap));
            assert!(capped_layout.name.width >= capped_tokens.name_min);
        })
        .unwrap();
}
