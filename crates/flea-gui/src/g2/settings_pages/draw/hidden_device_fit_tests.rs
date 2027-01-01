//! Unit tests for binary-search fitting call budgets, multi-span highlight mapping, and sibling distinctness.
use super::*;
use std::cell::Cell;
use std::collections::HashMap;

fn mono_width(text: &str, char_w: f32) -> f32 {
    text.chars().count() as f32 * char_w
}

fn fit_distinct_label(
    text: &str,
    others: &[&str],
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> (String, Vec<KeptSpan>) {
    let gs: Vec<&str> = text.graphemes(true).collect();
    let other_gs: Vec<Vec<&str>> = others.iter().map(|s| s.graphemes(true).collect()).collect();
    let other_slices: Vec<&[&str]> = other_gs.iter().map(Vec::as_slice).collect();
    let mut cache = HashMap::new();
    distinct::fit_distinct_label_prepped(&gs, &other_slices, &mut cache, max_w, true, measure)
}

fn fit_distinct_caption(
    disambiguator: &str,
    others: &[&str],
    max_w: f32,
    measure: &mut impl FnMut(&str) -> f32,
) -> Option<String> {
    let (ns, body, _, had_lead, had_trail) = caption_parts(disambiguator);
    let gs: Vec<&str> = body.graphemes(true).collect();
    let other_parts: Vec<(&str, Vec<&str>)> = others
        .iter()
        .map(|o| {
            let (ons, obody, ..) = caption_parts(o);
            (ons, obody.graphemes(true).collect())
        })
        .collect();
    let other_slices: Vec<(&str, &[&str])> = other_parts
        .iter()
        .map(|(ons, v)| (*ons, v.as_slice()))
        .collect();
    let spec = distinct::CaptionSpec {
        ns,
        had_lead,
        had_trail,
        gs: &gs,
    };
    let mut cache = HashMap::new();
    distinct::fit_distinct_caption_prepped(spec, &other_slices, &mut cache, max_w, measure)
        .map(|(s, _)| s)
}

#[test]
fn binary_search_middle_and_caption_fit_stay_within_seven_measure_calls() {
    let calls = Cell::new(0usize);
    let label = "Thunderbolt NVMe Studio Archive Volume 01";
    let (fitted, spans) = fit_middle_text(label, 138., |s| {
        calls.set(calls.get() + 1);
        mono_width(s, 12.)
    });
    assert!(
        calls.get() <= 7,
        "fit_middle_text must use <= 7 measure calls, used {}",
        calls.get()
    );
    assert!(mono_width(&fitted, 12.) <= 138.);
    assert!(fitted.contains(ELLIPSIS) && !fitted.contains("..."));
    assert_eq!(spans.len(), 2);

    for (cap, budget) in [
        ("\u{2026}ge-pool-vol-01", 104.),
        ("partuuid:89abcdef", 104.),
        ("nvme0n1p4", 85.),
    ] {
        calls.set(0);
        let fitted = fit_caption_text(cap, budget, &mut |s| {
            calls.set(calls.get() + 1);
            mono_width(s, 10.2)
        })
        .expect("caption fits");
        assert!(
            calls.get() <= 7,
            "fit_caption_text({cap:?}) must use <= 7 measure calls, used {}",
            calls.get()
        );
        assert!(mono_width(&fitted, 10.2) <= budget);
        assert!(!fitted.contains("..."));
    }
}

#[test]
fn map_elided_runs_preserves_both_prefix_and_suffix_when_highlight_spans_cut() {
    let orig = "Thunderbolt NVMe Studio Archive Volume 01";
    let (fitted, spans) = fit_middle_text(orig, 260., |s| mono_width(s, 8.4));
    assert_eq!(spans.len(), 2);
    let head_len = spans[0].len;
    let tail_orig = spans[1].orig_start;
    assert!(head_len < tail_orig);

    // Highlight starts inside head and ends inside tail, spanning the elided cut.
    let mapped = map_elided_runs(
        orig.chars().count(),
        (head_len - 3, tail_orig - (head_len - 3) + 4),
        &spans,
    );
    assert_eq!(
        mapped.len(),
        2,
        "must preserve both surviving ranges: {fitted:?}"
    );
    assert_eq!(mapped[0], (head_len - 3, 3));
    assert_eq!(mapped[1], (spans[1].fitted_start, 4));
}

#[test]
fn distinct_sibling_windows_separate_all_three_counterexamples_within_budget() {
    // 1. nvme0n1p4 vs nvme1n1p4 at narrow t20 width
    let c1 = fit_distinct_caption("nvme0n1p4", &["nvme1n1p4"], 92., &mut |s| {
        mono_width(s, 10.2)
    })
    .unwrap();
    let c2 = fit_distinct_caption("nvme1n1p4", &["nvme0n1p4"], 92., &mut |s| {
        mono_width(s, 10.2)
    })
    .unwrap();
    assert_ne!(c1, c2);
    assert!(
        c1.contains("nvme0") && c2.contains("nvme1"),
        "got {c1:?} vs {c2:?}"
    );
    assert!(mono_width(&c1, 10.2) <= 92. && mono_width(&c2, 10.2) <= 92.);

    // 2. pool1-vol-01 vs pool2-vol-01 (both short and truncated mapper forms)
    let p1 = fit_distinct_caption(
        "\u{2026}ge-pool1-vol-01",
        &["\u{2026}ge-pool2-vol-01"],
        104.,
        &mut |s| mono_width(s, 10.2),
    )
    .unwrap();
    let p2 = fit_distinct_caption(
        "\u{2026}ge-pool2-vol-01",
        &["\u{2026}ge-pool1-vol-01"],
        104.,
        &mut |s| mono_width(s, 10.2),
    )
    .unwrap();
    assert_ne!(p1, p2);
    assert!(
        p1.contains("pool1") && p2.contains("pool2"),
        "got {p1:?} vs {p2:?}"
    );
    assert!(mono_width(&p1, 10.2) <= 104. && mono_width(&p2, 10.2) <= 104.);

    // 3. Captionless middle-word collision
    let l1_orig = "Thunderbolt NVMe Studio Archive Volume 01";
    let l2_orig = "Thunderbolt NVMe Studio Backups Volume 01";
    let (l1, s1) = fit_distinct_label(l1_orig, &[l2_orig], 138., &mut |s| mono_width(s, 12.));
    let (l2, _) = fit_distinct_label(l2_orig, &[l1_orig], 138., &mut |s| mono_width(s, 12.));
    assert_ne!(l1, l2);
    assert!(
        l1.contains("Archive") && l2.contains("Backups"),
        "got {l1:?} vs {l2:?}"
    );
    assert!(mono_width(&l1, 12.) <= 138. && mono_width(&l2, 12.) <= 138.);
    let arch_start = l1_orig.find("Archive").unwrap();
    let hi = map_elided_runs(l1_orig.chars().count(), (arch_start, 7), &s1);
    assert_eq!(hi.len(), 1);
    let highlighted: String = l1.chars().skip(hi[0].0).take(hi[0].1).collect();
    assert_eq!(highlighted, "Archive");
}

fn narrow_t20_metrics() -> super::super::layout::LayoutMetrics {
    super::super::layout::LayoutMetrics {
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
fn end_to_end_64_row_128_byte_tie_converges_distinct_within_strict_shaping_budget() {
    use super::super::layout::{compute_hidden_layouts_with, HiddenInput};
    use std::collections::HashSet;

    let head = "A".repeat(60);
    let tail = "B".repeat(66);
    let items: Vec<HiddenInput> = (0..64)
        .map(|i| HiddenInput {
            id: format!("hiddenDevice:partuuid:00000000-0000-0000-0000-{i:012}"),
            bold: false,
            drive_name: format!("{head}{i:02}{tail}"),
            disambiguator: String::new(),
            action_text: "Show".into(),
        })
        .collect();

    let calls = Cell::new(0usize);
    let layouts = compute_hidden_layouts_with(
        &items,
        &narrow_t20_metrics(),
        &mut |_, s| {
            calls.set(calls.get() + 1);
            mono_width(s, 12.)
        },
        &mut |s| {
            calls.set(calls.get() + 1);
            mono_width(s, 10.2)
        },
    );
    assert_eq!(layouts.len(), 64);
    let distinct: HashSet<(String, String)> = layouts
        .iter()
        .map(|l| {
            assert!(!l.display_label.contains("..."));
            (
                l.display_label.to_lowercase(),
                l.fitted_caption.to_lowercase(),
            )
        })
        .collect();
    assert_eq!(distinct.len(), 64, "all 64 final pairs must be distinct");
    // 1 shared Show measurement + 1 full label + <=7 middle bsearch + <=7 distinct bsearch = <=15 calls/row (+1).
    let max_total = 1 + 64 * 15;
    println!("SHAPING_SINGLE_SPAN_64={}", calls.get());
    assert!(
        calls.get() <= max_total,
        "64-row 128-byte tie used {} shaping calls (> {max_total})",
        calls.get()
    );
}

#[test]
fn global_distinctness_resolves_three_way_and_four_way_cross_group_ties() {
    use super::super::layout::{compute_hidden_layouts_with, HiddenInput};
    use std::collections::HashSet;

    let m = narrow_t20_metrics();
    let assert_all_distinct = |label: &str, items: Vec<HiddenInput>| {
        let layouts =
            compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
                mono_width(s, 10.2)
            });
        let pairs: HashSet<(String, String)> = layouts
            .iter()
            .map(|l| {
                assert!(!l.display_label.contains("...") && !l.fitted_caption.contains("..."));
                (
                    l.display_label.to_lowercase(),
                    l.fitted_caption.to_lowercase(),
                )
            })
            .collect();
        assert_eq!(
            pairs.len(),
            items.len(),
            "{label}: expected {} distinct pairs, got {layouts:?}",
            items.len()
        );
    };

    // 1. 3-way captionless tie
    assert_all_distinct(
        "3-way",
        [
            "Thunderbolt NVMe Studio Archive Project 1 Volume 01",
            "Thunderbolt NVMe Studio Archive Project 2 Volume 01",
            "Thunderbolt NVMe Studio Backups Project 1 Volume 01",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| HiddenInput {
            id: format!("hiddenDevice:partuuid:3way-{i}"),
            bold: false,
            drive_name: name.into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        })
        .collect(),
    );

    // 2. 4-way captioned cross-group tie
    assert_all_distinct(
        "4-way-captioned",
        [
            "\u{2026}ge-pool1-vol-01",
            "\u{2026}ge-pool2-vol-01",
            "\u{2026}ge-pool1-vol-02",
            "\u{2026}ge-pool2-vol-02",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, cap)| HiddenInput {
            id: format!("hiddenDevice:device:/dev/mapper/pool-{i}"),
            bold: false,
            drive_name: "Archive".into(),
            disambiguator: cap.into(),
            action_text: "Show".into(),
        })
        .collect(),
    );

    // 3. 4-way captionless cross-group tie
    assert_all_distinct(
        "4-way-captionless",
        [
            "Thunderbolt NVMe Studio Archive Volume 01",
            "Thunderbolt NVMe Studio Archive Volume 02",
            "Thunderbolt NVMe Studio Backups Volume 01",
            "Thunderbolt NVMe Studio Backups Volume 02",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, name)| HiddenInput {
            id: format!("hiddenDevice:partuuid:4way-{i}"),
            bold: false,
            drive_name: name.into(),
            disambiguator: String::new(),
            action_text: "Show".into(),
        })
        .collect(),
    );
}

#[test]
fn cartesian_product_64_row_128_byte_tie_converges_distinct_and_bounded() {
    use super::super::layout::{compute_hidden_layouts_with, HiddenInput};
    use flea::ui_logic_settings_pages::pages::canonical_fold;
    use std::collections::HashSet;

    let head = "A".repeat(20);
    let mid = "B".repeat(38);
    let tail = "C".repeat(67);
    let mut items = Vec::with_capacity(64);
    for side in ['X', 'Y'] {
        for n in 0..32usize {
            let name = format!("{head}{side}{mid}{n:02}{tail}");
            assert_eq!(name.len(), 128);
            items.push(HiddenInput {
                id: format!("hiddenDevice:partuuid:00000000-0000-0000-{side:04}-{n:012}"),
                bold: false,
                drive_name: name,
                disambiguator: String::new(),
                action_text: "Show".into(),
            });
        }
    }

    let calls = Cell::new(0usize);
    let layouts = compute_hidden_layouts_with(
        &items,
        &narrow_t20_metrics(),
        &mut |_, s| {
            calls.set(calls.get() + 1);
            mono_width(s, 12.)
        },
        &mut |s| {
            calls.set(calls.get() + 1);
            mono_width(s, 10.2)
        },
    );
    assert_eq!(layouts.len(), 64);
    let distinct: HashSet<(String, String)> = layouts
        .iter()
        .map(|l| {
            assert!(!l.display_label.contains("...") && !l.fitted_caption.contains("..."));
            (
                canonical_fold(&l.display_label),
                canonical_fold(&l.fitted_caption),
            )
        })
        .collect();
    assert_eq!(
        distinct.len(),
        64,
        "all 64 Cartesian-product pairs must be distinct under canonical_fold"
    );
    let max_total = 1 + 64 * 36;
    println!("SHAPING_CARTESIAN_64_FIT={}", calls.get());
    assert!(
        calls.get() <= max_total,
        "64-row Cartesian-product tie used {} shaping calls (> {max_total})",
        calls.get()
    );
}
