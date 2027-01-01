//! Worst-case 64-row canonical_fold budget stress tests (strict <= 4,160 calls across layout + a11y).
use super::super::layout::{compute_hidden_layouts_with, HiddenInput, LayoutMetrics};
use super::*;
use flea::jsondoc::parse;
use flea::ui_logic_settings_pages::pages::{canonical_fold, places_rows, State};
use flea::ui_logic_settings_pages::rows::Kind;
use flea::ui_logic_settings_pages::Text;
use std::collections::HashSet;

const MAX_FOLD_BUDGET: usize = 64 * 65;

fn mono_width(text: &str, char_w: f32) -> f32 {
    text.chars().count() as f32 * char_w
}

fn narrow_hu_metrics() -> LayoutMetrics {
    LayoutMetrics {
        width: 210.,
        pad_x: 20.,
        mark_slot: 27.,
        gap: 13.,
        inner_gap: 9.,
        name_floor: 24.,
        min_inline_cap: 68.,
        line2_room: 129.,
        btn_pad_x: 14.,
    }
}

fn medium_en_metrics() -> LayoutMetrics {
    LayoutMetrics {
        width: 302.,
        pad_x: 20.,
        mark_slot: 27.,
        gap: 13.,
        inner_gap: 9.,
        name_floor: 24.,
        min_inline_cap: 68.,
        line2_room: 221.,
        btn_pad_x: 14.,
    }
}

#[test]
fn cjk_cascade_64_row_fixture_stays_distinct_and_within_fold_budget() {
    let m = narrow_hu_metrics();
    let mut items: Vec<HiddenInput> = (0..60usize)
        .map(|i| {
            let mut name = String::with_capacity(16 * 3);
            for j in 0..15usize {
                name.push(char::try_from(0x4E00u32 + (15 * i + j) as u32).unwrap());
            }
            name.push('0');
            HiddenInput {
                id: format!("hiddenDevice:device:/dev/{name}"),
                bold: false,
                drive_name: "Backup".into(),
                disambiguator: name,
                action_text: "Megjelen\u{00ed}t\u{00e9}s".into(),
            }
        })
        .collect();
    for tail in ["10", "61", "62", "63"] {
        items.push(HiddenInput {
            id: format!("hiddenDevice:device:/dev/{tail}"),
            bold: false,
            drive_name: "Backup".into(),
            disambiguator: tail.into(),
            action_text: "Megjelen\u{00ed}t\u{00e9}s".into(),
        });
    }
    assert_eq!(items.len(), 64);

    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let all_folds = tags::all_fold_calls();
    let grapheme_folds = tags::grapheme_fold_calls();
    println!("R10_CJK_CASCADE_FOLDS grapheme={grapheme_folds} all={all_folds}");

    assert_eq!(layouts.len(), 64);
    let distinct_pairs: HashSet<(String, String)> = layouts
        .iter()
        .map(|l| {
            (
                canonical_fold(&l.display_label),
                canonical_fold(&l.fitted_caption),
            )
        })
        .collect();
    let distinct_caps: HashSet<String> = layouts
        .iter()
        .map(|l| canonical_fold(&l.fitted_caption))
        .collect();
    assert_eq!(distinct_pairs.len(), 64, "all 64 cascade pairs must differ");
    assert_eq!(
        distinct_caps.len(),
        64,
        "all 64 cascade captions must differ"
    );
    assert!(
        all_folds <= MAX_FOLD_BUDGET,
        "CJK cascade fixture exceeded fold budget: {all_folds} > {MAX_FOLD_BUDGET}"
    );
}

#[test]
fn cjk_4224_grapheme_blank_label_fallback_stays_distinct_and_within_fold_budget() {
    let mut entries = String::from(r#"{"places":{"hiddenDevices":["#);
    for i in 0..64usize {
        if i > 0 {
            entries.push(',');
        }
        let mut cjk = String::with_capacity(66 * 3);
        for j in 0..66usize {
            cjk.push(char::try_from(0x4E00u32 + (66 * i + j) as u32).unwrap());
        }
        entries.push_str(&format!(
            r#"{{"id":"device:/dev/{cjk}abcdefghijklmno","label":"\u2063"}}"#
        ));
    }
    entries.push_str("]}}");

    let data = parse(&entries).expect("fixture json parses");
    let items: Vec<HiddenInput> = places_rows(&State::new(&data))
        .into_iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .map(|row| {
            let label = match row.label {
                Text::Data(s) => s,
                other => panic!("expected Data label, got {other:?}"),
            };
            let caption = match row.caption {
                Text::Data(s) => s,
                Text::Empty => String::new(),
                other => panic!("unexpected caption {other:?}"),
            };
            HiddenInput {
                id: row.id,
                bold: false,
                drive_name: label,
                disambiguator: caption,
                action_text: "Show".into(),
            }
        })
        .collect();
    assert_eq!(items.len(), 64);

    let m = medium_en_metrics();
    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let all_folds = tags::all_fold_calls();
    let grapheme_folds = tags::grapheme_fold_calls();
    println!("R10_CJK_4224_FOLDS grapheme={grapheme_folds} all={all_folds}");

    let distinct: HashSet<(String, String)> = layouts
        .iter()
        .map(|l| {
            (
                canonical_fold(&l.display_label),
                canonical_fold(&l.fitted_caption),
            )
        })
        .collect();
    assert_eq!(
        distinct.len(),
        64,
        "all 64 blank-label CJK fallback rows must stay distinct"
    );
    assert!(
        all_folds <= MAX_FOLD_BUDGET,
        "4,224-CJK-grapheme fixture exceeded fold budget: {all_folds} > {MAX_FOLD_BUDGET}"
    );
}

#[test]
fn accessible_name_case_variant_64_row_stress_stays_unique_and_within_fold_budget() {
    let items: Vec<HiddenInput> = (0..64usize)
        .map(|mask| {
            let suffix: String = (0..6)
                .map(|bit| if (mask >> bit) & 1 == 1 { 'A' } else { 'a' })
                .collect();
            HiddenInput {
                id: format!("hiddenDevice:device:/dev/{suffix}"),
                bold: false,
                drive_name: "Backup".into(),
                disambiguator: String::new(),
                action_text: "Show".into(),
            }
        })
        .collect();
    let m = medium_en_metrics();

    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let all_folds = tags::all_fold_calls();
    println!("R10_A11Y_CASE_VARIANT_FOLDS all={all_folds}");

    let mut names = HashSet::with_capacity(128);
    for l in &layouts {
        assert!(
            names.insert(canonical_fold(&l.accessible_drive)),
            "duplicate accessible_drive: {:?}",
            l.accessible_drive
        );
        assert!(
            names.insert(canonical_fold(&l.accessible_button)),
            "duplicate accessible_button: {:?}",
            l.accessible_button
        );
    }
    assert_eq!(names.len(), 128);
    assert!(
        all_folds <= MAX_FOLD_BUDGET,
        "case-variant a11y stress exceeded fold budget: {all_folds} > {MAX_FOLD_BUDGET}"
    );
}
