//! Round 8 fitter and performance tests: compact Hungarian 500x720 fallback tags and prepped grapheme folds.
use super::super::layout::{compute_hidden_layouts_with, CaptionPlace, HiddenInput, LayoutMetrics};
use super::*;
use flea::ui_logic_settings_pages::pages::canonical_fold;
use std::cell::Cell;
use std::collections::HashSet;

fn mono_width(text: &str, char_w: f32) -> f32 {
    text.chars().count() as f32 * char_w
}

fn hu_500_t20_metrics() -> LayoutMetrics {
    LayoutMetrics {
        width: 242.,
        pad_x: 20.,
        mark_slot: 27.,
        gap: 13.,
        inner_gap: 9.,
        name_floor: 24.,
        min_inline_cap: 68.,
        line2_room: 161.,
        btn_pad_x: 14.,
    }
}

fn hu_caption_items(count: usize) -> Vec<HiddenInput> {
    (1..=count)
        .map(|n| {
            let tail = format!("{n:07}0");
            HiddenInput {
                id: format!("hiddenDevice:uuid:{tail}"),
                bold: false,
                drive_name: "WorkSSD".into(),
                disambiguator: tail,
                action_text: "Megjelen\u{00ed}t\u{00e9}s".into(),
            }
        })
        .collect()
}

#[test]
fn narrow_500_hu_10_and_64_row_fallback_captions_fit_within_line2_cap_room_and_bound_probes() {
    let m = hu_500_t20_metrics();
    let cap_room = 41.;
    for count in [10usize, 64] {
        let items = hu_caption_items(count);
        let calls = Cell::new(0usize);
        let layouts = compute_hidden_layouts_with(
            &items,
            &m,
            &mut |_, s| {
                calls.set(calls.get() + 1);
                mono_width(s, 12.)
            },
            &mut |s| {
                calls.set(calls.get() + 1);
                mono_width(s, 10.2)
            },
        );
        assert_eq!(layouts.len(), count);
        let mut seen = HashSet::with_capacity(count);
        for (i, layout) in layouts.iter().enumerate() {
            let w = mono_width(&layout.fitted_caption, 10.2);
            assert!(
                w <= cap_room,
                "count={count} row {i} caption {:?} width {w} exceeds line2_cap_room {cap_room}",
                layout.fitted_caption
            );
            assert!(!layout.fitted_caption.contains("..."));
            assert!(
                seen.insert((
                    canonical_fold(&layout.display_label),
                    canonical_fold(&layout.fitted_caption),
                )),
                "count={count} row {i} duplicate pair ({:?}, {:?})",
                layout.display_label,
                layout.fitted_caption
            );
        }
        assert_eq!(layouts[9].fitted_caption, "(10)");
        // Bounded probes: no 65-attempt futile ordinal loop (previous 64-row loop cost 3,584+ probes alone).
        let max_calls = 1 + count * 18;
        println!("R8_HU500_PROBES count={count} calls={}", calls.get());
        assert!(
            calls.get() <= max_calls,
            "count={count} used {} measurement probes (> {max_calls})",
            calls.get()
        );
    }

    // Tighter fallback budgets step cleanly through (n), #n, and n without exceeding budget,
    // and return None instead of oversized text when no tag family fits.
    let empty_avoid: HashSet<&str> = HashSet::new();
    assert!(
        tags::fit_unique_id_caption_avoiding(
            "hiddenDevice:uuid:00000100",
            10,
            9.0,
            &empty_avoid,
            &mut |s| mono_width(s, 10.2)
        )
        .is_none(),
        "9 px budget must return None instead of over-budget fallback text"
    );
    for (budget, expected_10) in [(32., "#10"), (22., "10")] {
        let mut owned_avoid: Vec<String> = Vec::new();
        let mut probes = 0usize;
        for n in 1..=64usize {
            let avoid: HashSet<&str> = owned_avoid.iter().map(String::as_str).collect();
            let (tag, w) = tags::fit_unique_id_caption_avoiding(
                &format!("hiddenDevice:uuid:{n:07}0"),
                n,
                budget,
                &avoid,
                &mut |s| {
                    probes += 1;
                    mono_width(s, 10.2)
                },
            )
            .expect("tag fits within budget");
            assert!(
                w <= budget,
                "budget={budget} n={n}: tag {tag:?} width {w} > {budget}"
            );
            if n == 10 {
                assert_eq!(tag, expected_10);
            }
            let folded = canonical_fold(&tag);
            assert!(!owned_avoid.contains(&folded), "duplicate tag {tag:?}");
            owned_avoid.push(folded);
        }
        assert!(
            probes <= 64 * 6,
            "budget={budget} used {probes} probes (> {})",
            64 * 6
        );
    }
}

#[test]
fn narrow_468_hu_10_and_64_row_captions_spill_to_line1_within_budget_without_clip() {
    let m = LayoutMetrics {
        width: 210.,
        pad_x: 20.,
        mark_slot: 27.,
        gap: 13.,
        inner_gap: 9.,
        name_floor: 24.,
        min_inline_cap: 68.,
        line2_room: 129.,
        btn_pad_x: 14.,
    };
    let line1_room = 129.;
    for count in [10usize, 64] {
        let items = hu_caption_items(count);
        let layouts =
            compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
                mono_width(s, 10.2)
            });
        assert_eq!(layouts.len(), count);
        let mut seen = HashSet::with_capacity(count);
        for (i, layout) in layouts.iter().enumerate() {
            assert!(
                layout.action_on_line2
                    && layout.two_line
                    && layout.caption_place == CaptionPlace::Line1,
                "count={count} row {i} must stack Show on line 2 and place caption on line 1"
            );
            assert!(
                !layout.fitted_caption.is_empty(),
                "count={count} row {i} must carry a distinguishing caption"
            );
            let lbl_w = mono_width(&layout.display_label, 12.);
            let cap_w = mono_width(&layout.fitted_caption, 10.2);
            assert!(
                lbl_w + m.inner_gap + cap_w <= line1_room,
                "count={count} row {i}: label {:?} ({lbl_w}) + gap + caption {:?} ({cap_w}) exceeds line1_room {line1_room}",
                layout.display_label,
                layout.fitted_caption
            );
            assert!(
                seen.insert((
                    canonical_fold(&layout.display_label),
                    canonical_fold(&layout.fitted_caption),
                )),
                "count={count} row {i} duplicate pair ({:?}, {:?})",
                layout.display_label,
                layout.fitted_caption
            );
        }
        if count == 64 {
            assert_ne!(
                layouts[9].fitted_caption, layouts[10].fitted_caption,
                "rows 10 and 11 must have distinct line-1 captions"
            );
        }
    }
}

#[test]
fn accented_64_row_128_byte_fixture_bounds_canonical_fold_calls_to_linear_prepped_keys() {
    let head = "\u{00e9}".repeat(31);
    let tail = "\u{00e9}".repeat(32);
    let items: Vec<HiddenInput> = (0..64usize)
        .map(|i| {
            let name = format!("{head}{i:02}{tail}");
            assert_eq!(name.len(), 128);
            HiddenInput {
                id: format!("hiddenDevice:partuuid:00000000-0000-0000-0000-{i:012}"),
                bold: false,
                drive_name: name,
                disambiguator: String::new(),
                action_text: "Show".into(),
            }
        })
        .collect();
    let m = LayoutMetrics {
        width: 302.,
        pad_x: 20.,
        mark_slot: 27.,
        gap: 13.,
        inner_gap: 9.,
        name_floor: 24.,
        min_inline_cap: 68.,
        line2_room: 221.,
        btn_pad_x: 14.,
    };

    tags::reset_fold_calls();
    let layouts =
        compute_hidden_layouts_with(&items, &m, &mut |_, s| mono_width(s, 12.), &mut |s| {
            mono_width(s, 10.2)
        });
    let grapheme_folds = tags::grapheme_fold_calls();
    let all_folds = tags::all_fold_calls();
    println!("R8_ACCENTED_64_FOLDS grapheme={grapheme_folds} all={all_folds}");

    assert_eq!(layouts.len(), 64);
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
        "all 64 accented rows must stay distinct"
    );
    assert!(
        grapheme_folds <= 64 * 65,
        "grapheme canonical_fold calls must stay <= {} (linear in N*G), got {grapheme_folds}",
        64 * 65
    );
    assert!(
        all_folds <= 64 * 65,
        "total canonical_fold calls across layout pass must stay <= {}, got {all_folds}",
        64 * 65
    );
    assert_eq!(tags::fold_graphemes(&["\u{00a0}"]), vec![" "]);
}

impl crate::g2::settings_pages::SettingsView {
    pub(crate) fn test_hidden_captions(
        &self,
        width: f32,
        window: &gpui::Window,
    ) -> Vec<(String, String, String)> {
        let mut lines: Vec<crate::g2::settings_pages::draw::Line<'_>> = if self.panel.searching() {
            let mut hit = 0usize;
            let mut out = Vec::new();
            for group in &self.panel.results {
                let rows = self.panel.everything_rows(group.section);
                if group.hits.is_empty() {
                    hit += 1;
                    continue;
                }
                for found in &group.hits {
                    out.push(crate::g2::settings_pages::draw::Line::result(
                        &rows[found.row],
                        found.run,
                        Some(hit),
                        hit == self.panel.hit,
                    ));
                    hit += 1;
                }
            }
            out
        } else {
            self.panel
                .rows
                .iter()
                .enumerate()
                .map(|(i, r)| crate::g2::settings_pages::draw::Line::row(r, i, false))
                .collect()
        };
        self.layout_hidden_devices(&mut lines, width, window);
        lines
            .into_iter()
            .filter_map(|line| {
                let l = line.hidden?;
                Some((line.row.id.clone(), l.display_label, l.fitted_caption))
            })
            .collect()
    }
}
