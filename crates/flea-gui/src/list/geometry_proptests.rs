use super::{resolve, Column, StoredWidths, Switched, Tokens, MAX_WIDTH, MIN_WIDTH};
use crate::list::{
    header::Drag,
    pane::{Grow, Held, Pane},
    Metrics,
};
use gpui::{
    proptest::{self, prelude::*, test_runner::RngSeed},
    px,
};
use std::rc::Rc;

fn offsets() -> impl Strategy<Value = f32> {
    prop_oneof![
        1 => Just(f32::MIN),
        1 => Just(f32::MAX),
        1 => Just(0.),
        6 => (-8_000..8_001).prop_map(|value| value as f32),
    ]
}

proptest::proptest! {
    #![proptest_config(ProptestConfig {
        cases: 112,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0),
        ..ProptestConfig::default()
    })]

    #[test]
    fn resolved_columns_fit_after_resizes(
        width in 0..12_000u16,
        body in 8..32u8,
        advance in 8..33u8,
        flags in any::<[bool; 5]>(),
        saved in any::<[u16; 5]>(),
        deltas in proptest::collection::vec((0..5usize, offsets()), 1..12),
        dual in any::<bool>(),
        order in Just(["mode", "size", "date", "created", "kind"]).prop_shuffle(),
    ) {
        let metrics = Metrics::at(px(f32::from(body)));
        let tokens = Tokens::measure(
            metrics.pad, metrics.slot, metrics.gap, f32::from(advance) / 2., f32::from(body),
        ).for_dual(dual);
        let width = (f32::from(width) / 4. - metrics.lane).max(0.);
        let mut stored = StoredWidths::default();
        let order = format!(r#"{{"columnOrder":["{}"]}}"#, order.join(r#"",""#));
        let mut switched = Switched::from_settings(&flea::jsondoc::parse(&order).unwrap());
        for column in Column::ALL {
            switched = switched.with(column, flags[column.slot()]);
            stored = stored.with(column, u32::from(saved[column.slot()]));
        }
        switched = switched.for_dual(dual);
        for (slot, delta) in deltas {
            let column = Column::ALL[slot];
            let before = resolve(width, &tokens, switched, stored);
            if let Some(cell) = before.cell(column) {
                let mut drag = Drag::default();
                drag.begin(column, cell.x, cell.width);
                let moved = drag.move_to(column, cell.x + delta);
                let commit = drag.end();
                prop_assert_eq!(moved, delta.abs() >= 1.);
                prop_assert_eq!(moved, commit.is_some());
                if let Some((key, resized)) = commit {
                    prop_assert_eq!(key, column);
                    prop_assert!((MIN_WIDTH..=MAX_WIDTH).contains(&resized));
                    prop_assert_eq!(resized as f32, (cell.width - delta).round().clamp(
                        MIN_WIDTH as f32, MAX_WIDTH as f32,
                    ));
                    stored = stored.with(column, resized);
                }
            }

            let layout = resolve(width, &tokens, switched, stored);
            let reserved = tokens.pad + layout.name.x;
            prop_assert!(layout.name.width.is_finite() && layout.name.width >= 0.);
            if width >= reserved + tokens.name_min {
                prop_assert!(layout.name.width >= tokens.name_min);
            }
            let mut right = layout.name.right();
            for key in switched.order().columns() {
                if let Some(cell) = layout.cell(key) {
                    let wanted = tokens.wanted(key, stored);
                    let floor = wanted.min(tokens.measured[key.slot()]);
                    prop_assert!(switched.on(key));
                    prop_assert!(cell.x.is_finite() && cell.x >= right);
                    prop_assert!(cell.width >= floor && cell.width <= wanted);
                    right = cell.right();
                }
            }
            prop_assert!((right + tokens.pad - width.max(reserved)).abs() <= 0.01);
        }
    }

    #[test]
    fn visible_spans_stay_within_the_listing(
        total in prop_oneof![1 => Just(0), 1 => Just(1), 1 => Just(100_000), 5 => 2..512usize],
        row in 1..128u8,
        height in prop_oneof![1 => Just(0), 5 => 1..1200u16],
        header in 0..32u8,
        extra in 0..120u8,
        expanded in any::<bool>(),
        offset in offsets(),
    ) {
        let row = f32::from(row);
        let height = f32::from(height);
        let grow = Grow { at: total / 2, band: if expanded { f32::from(extra) } else { 0. } };
        let mut pane = Pane::at_row_height("/files".into(), height, row);
        pane.held = Rc::new(Held { listing: 1, total, start: 0, rows: Vec::new() });
        let extent = grow.content(total, row) + f32::from(header);
        pane.scroll_extent = Some(extent);
        pane.scroll_to(offset);
        prop_assert_eq!(pane.scroll_y, offset.clamp(0., (extent - height).max(0.)));
        let (first, end) = grow.span(pane.scroll_y, pane.viewport_height(), pane.row_height(), total);
        prop_assert!(first <= end && end <= total, "span {:?} for {} rows", (first, end), total);
        if grow.band == 0. {
            let row = row as usize;
            let expected_first = (pane.scroll_y as usize / row).min(total);
            let expected_end = ((pane.scroll_y + height) as usize).div_ceil(row).min(total);
            prop_assert_eq!((first, end), (expected_first, expected_end));
        }
    }
}
