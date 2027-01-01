//! Payload-before-decoration comparison keys, dual-key a11y, and 64-row fold-budget tests.
use super::super::layout::{
    compute_hidden_layouts_with, HiddenDeviceLayout, HiddenInput, LayoutMetrics,
};
use super::*;
use flea::jsondoc::parse;
use flea::ui_logic_settings_pages::pages::{
    canonical_fold, canonical_fold_untrimmed, places_rows, State,
};
use flea::ui_logic_settings_pages::rows::Kind;
use flea::ui_logic_settings_pages::Text;
use std::collections::{HashMap, HashSet};

const MAX_FOLD_BUDGET: usize = 64 * 65;

fn mono_width(text: &str, char_w: f32) -> f32 {
    text.chars().count() as f32 * char_w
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

fn places_hidden_inputs(entries: &str) -> Vec<HiddenInput> {
    let data = parse(entries).expect("fixture json parses");
    places_rows(&State::new(&data))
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
        .collect()
}

fn a11y_payload_key(label: &str) -> String {
    let fold_drive = |drive: &str| {
        if let Some((name, rest)) = drive.split_once(", ") {
            format!(
                "{}, {}",
                canonical_fold(name),
                tags::fold_caption_payload(rest)
            )
        } else {
            canonical_fold(drive)
        }
    };
    if let Some(inner) = label
        .strip_prefix("Show (")
        .and_then(|rest| rest.strip_suffix(')'))
    {
        format!("show ({})", fold_drive(inner))
    } else {
        fold_drive(label)
    }
}

fn assert_unique_64_layouts(layouts: &[HiddenDeviceLayout], label: &str) {
    assert_eq!(layouts.len(), 64);
    let distinct_pairs: HashSet<(String, String)> = layouts
        .iter()
        .map(|l| {
            (
                tags::fold_label_key(&l.display_label),
                tags::fold_caption_key(&l.fitted_caption),
            )
        })
        .collect();
    assert_eq!(
        distinct_pairs.len(),
        64,
        "all 64 {label} display pairs must stay distinct"
    );
    let mut whole = HashSet::with_capacity(128);
    let mut payload = HashSet::with_capacity(128);
    for l in layouts {
        for name in [&l.accessible_drive, &l.accessible_button] {
            assert!(
                whole.insert(canonical_fold(name)),
                "{label}: duplicate whole a11y name {name:?}"
            );
            assert!(
                payload.insert(a11y_payload_key(name)),
                "{label}: duplicate payload a11y name {name:?}"
            );
        }
    }
    assert_eq!((whole.len(), payload.len()), (128, 128));
}

#[test]
fn combining_mark_64_row_255_byte_fixture_stays_distinct_and_within_fold_budget() {
    let mut entries = String::from(r#"{"places":{"hiddenDevices":["#);
    for p in 0..32usize {
        for b in 0..2usize {
            if p > 0 || b > 0 {
                entries.push(',');
            }
            let mut body = String::with_capacity(75 * 3);
            for n in 0..75usize {
                let letter = (if b == 0 { b'A' } else { b'a' } + (n % 26) as u8) as char;
                let off = p * 3 + n / 26;
                let mark = char::try_from(0x0300u32 + (off + usize::from(off >= 0x4f)) as u32)
                    .expect("valid combining diacritical mark");
                body.push(letter);
                body.push(mark);
            }
            let id = format!("device:/dev/{p:02}{body}{b}abcdefghijklmno");
            assert_eq!(id.len(), 255, "fixture ID must stay exact 255-byte cap");
            entries.push_str(&format!(r#"{{"id":"{id}","label":"\u2063"}}"#));
        }
    }
    entries.push_str("]}}");

    let items = places_hidden_inputs(&entries);
    assert_eq!(items.len(), 64);

    let m = medium_en_metrics();
    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let all_folds = tags::all_fold_calls();
    let grapheme_folds = tags::grapheme_fold_calls();
    println!("R11_COMBINING_64_FOLDS grapheme={grapheme_folds} all={all_folds}");

    assert_unique_64_layouts(&layouts, "combining-mark");
    assert!(
        grapheme_folds <= 64,
        "batched row grapheme folding must cost <= 64 calls, got {grapheme_folds}"
    );
    assert!(
        all_folds <= MAX_FOLD_BUDGET,
        "combining-mark 64-row fixture exceeded fold budget: {all_folds} > {MAX_FOLD_BUDGET}"
    );
}

#[test]
fn payload_before_decoration_folds_boundary_joiners_and_preserves_interior_joiners() {
    assert_eq!(
        tags::fold_caption_key("(\u{2026}0\u{200d})"),
        tags::fold_caption_key("(\u{2026}0)")
    );
    assert_eq!(
        tags::fold_caption_key("(\u{2026}0\u{200c})"),
        tags::fold_caption_key("(\u{2026}0)")
    );
    assert_eq!(
        tags::fold_caption_key("(device:\u{2026}0\u{200d})"),
        tags::fold_caption_key("(device:\u{2026}0)")
    );
    assert_eq!(
        tags::fold_caption_key("(d:\u{200d}0)"),
        tags::fold_caption_key("(d:0)")
    );
    assert_ne!(
        tags::fold_caption_key("(A\u{200d}B)"),
        tags::fold_caption_key("(AB)")
    );
    assert_eq!(
        tags::fold_label_key("Backup\u{200d}\u{2026}"),
        tags::fold_label_key("Backup\u{2026}")
    );

    // Batched row normalization matches individual canonical_fold_untrimmed across tricky scalars
    // and falls back cleanly when an input grapheme contains ASCII Unit Separator U+001F.
    let mut cache = HashMap::new();
    let sample = ["A\u{0300}", "\u{03a3}", "\u{200b}", "\u{00a0}", "e\u{0301}"];
    tags::warm_row_graphemes(&sample, &mut cache);
    for g in sample {
        assert_eq!(
            cache.get(g).map(String::as_str),
            Some(canonical_fold_untrimmed(g).as_str())
        );
    }
    let mut us_cache = HashMap::new();
    let with_us = ["\u{001f}\u{0300}", "A\u{0301}"];
    tags::warm_row_graphemes(&with_us, &mut us_cache);
    for g in with_us {
        assert_eq!(
            us_cache.get(g).map(String::as_str),
            Some(canonical_fold_untrimmed(g).as_str())
        );
    }

    // Cross-role a11y: "Backup\u{200d}" Show button collides with outer row "Show (Backup)".
    let items = vec![
        HiddenInput {
            id: "hiddenDevice:uuid:11111111".into(),
            bold: false,
            drive_name: "Backup\u{200d}".into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        },
        HiddenInput {
            id: "hiddenDevice:uuid:22222222".into(),
            bold: false,
            drive_name: "Show (Backup)".into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        },
    ];
    let layouts = compute_hidden_layouts_with(
        &items,
        &medium_en_metrics(),
        &mut |_, s| mono_width(s, 12.),
        &mut |s| mono_width(s, 10.2),
    );
    assert!(
        layouts[0].accessible_button.contains("uuid:11111111")
            && layouts[0].accessible_drive.contains("uuid:11111111"),
        "Backup+ZWJ row must receive ID-bearing a11y names: {:?}",
        layouts[0]
    );
    assert!(
        layouts[1].accessible_button.contains("uuid:22222222")
            && layouts[1].accessible_drive.contains("uuid:22222222"),
        "Show (Backup) row must receive ID-bearing a11y names: {:?}",
        layouts[1]
    );
}

#[test]
fn dual_key_a11y_catches_literal_joiner_inside_show_wrapper_and_preserves_interior_joiners() {
    for (joiner, tag) in [('\u{200d}', "zwj"), ('\u{200c}', "zwnj")] {
        let items = vec![
            HiddenInput {
                id: "hiddenDevice:uuid:11111111".into(),
                bold: false,
                drive_name: format!("Backup{joiner}"),
                disambiguator: String::new(),
                action_text: "Show".into(),
            },
            HiddenInput {
                id: "hiddenDevice:uuid:22222222".into(),
                bold: false,
                drive_name: format!("Show (Backup{joiner})"),
                disambiguator: String::new(),
                action_text: "Show".into(),
            },
        ];
        let layouts = compute_hidden_layouts_with(
            &items,
            &medium_en_metrics(),
            &mut |_, s| mono_width(s, 12.),
            &mut |s| mono_width(s, 10.2),
        );
        let controls = [
            layouts[0].accessible_drive.as_str(),
            layouts[0].accessible_button.as_str(),
            layouts[1].accessible_drive.as_str(),
            layouts[1].accessible_button.as_str(),
        ];
        let id1_count = controls
            .iter()
            .filter(|s| s.contains("uuid:11111111"))
            .count();
        let id2_count = controls
            .iter()
            .filter(|s| s.contains("uuid:22222222"))
            .count();
        assert_eq!(
            (id1_count, id2_count),
            (2, 2),
            "{tag}: both rows must promote to ID-bearing a11y names: {controls:?}"
        );
        let whole: HashSet<String> = controls.iter().map(|s| canonical_fold(s)).collect();
        let payload: HashSet<String> = controls.iter().map(|s| a11y_payload_key(s)).collect();
        assert_eq!(
            (whole.len(), payload.len()),
            (4, 4),
            "{tag}: all 4 controls must have distinct whole and payload keys: {controls:?}"
        );
    }

    // Genuine interior shaping joiners remain distinct without promoting to record IDs.
    let interior = vec![
        HiddenInput {
            id: "hiddenDevice:uuid:11111111".into(),
            bold: false,
            drive_name: "A\u{200d}B".into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        },
        HiddenInput {
            id: "hiddenDevice:uuid:22222222".into(),
            bold: false,
            drive_name: "AB".into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        },
    ];
    let interior_layouts = compute_hidden_layouts_with(
        &interior,
        &medium_en_metrics(),
        &mut |_, s| mono_width(s, 12.),
        &mut |s| mono_width(s, 10.2),
    );
    assert_eq!(interior_layouts[0].accessible_drive, "A\u{200d}B");
    assert_eq!(interior_layouts[1].accessible_drive, "AB");
}

#[test]
fn literal_ellipsis_64_row_fixture_stays_distinct_and_within_fold_budget() {
    let prefix = format!("device:/dev/{}/", "A\u{2026}".repeat(56));
    let mut entries = String::from(r#"{"places":{"hiddenDevices":["#);
    for mask in 0..64usize {
        if mask > 0 {
            entries.push(',');
        }
        let s = |bit: usize| if (mask >> bit) & 1 != 0 { " " } else { "" };
        let e = '\u{2026}';
        let tag = format!(
            "A{}{e}{}B{}{e}{}C{}{e}{}D",
            s(0),
            s(1),
            s(2),
            s(3),
            s(4),
            s(5)
        );
        let id = format!("{prefix}{tag}");
        assert!(id.len() <= 256, "fixture ID must stay within 256-byte cap");
        entries.push_str(&format!(r#"{{"id":"{id}","label":"WorkSSD"}}"#));
    }
    entries.push_str("]}}");

    let items = places_hidden_inputs(&entries);
    assert_eq!(items.len(), 64);

    let m = medium_en_metrics();
    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let all_folds = tags::all_fold_calls();
    let grapheme_folds = tags::grapheme_fold_calls();
    println!("R12_ELLIPSIS_64_FOLDS grapheme={grapheme_folds} all={all_folds}");

    assert_unique_64_layouts(&layouts, "literal-ellipsis");
    assert!(
        all_folds <= MAX_FOLD_BUDGET,
        "literal-ellipsis 64-row fixture exceeded fold budget: {all_folds} > {MAX_FOLD_BUDGET}"
    );

    // Single-pass ellipsis folding must match per-segment canonical_fold in 1 counted call.
    for sample in [
        "A \u{2026} B\u{200d}\u{2026}\u{200c}C",
        "\u{0391}\u{03a3}\u{2026}\u{0391}",
        " \u{200b}\u{2026} \u{200d} ",
        "a\u{0301}\u{2026}\u{0301}b",
    ] {
        let expected: String = sample
            .split('\u{2026}')
            .map(canonical_fold)
            .collect::<Vec<_>>()
            .join("\u{2026}");
        tags::reset_fold_calls();
        assert_eq!(tags::fold_label_key(sample), expected);
        assert_eq!(tags::all_fold_calls(), 1);
    }
}
