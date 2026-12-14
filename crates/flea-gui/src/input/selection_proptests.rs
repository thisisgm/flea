use super::{
    super::{positions::Rows, update_band, Band, Frame},
    Selection,
};
use gpui::{
    point,
    proptest::{self, prelude::*, test_runner::RngSeed},
    px, size, Bounds, Pixels, Point,
};

#[derive(Clone, Copy, Debug)]
enum Action {
    Click(usize),
    Shift(usize),
    Toggle(usize),
    All(bool),
    Clear,
    Band((f32, f32), (f32, f32), bool),
}

fn totals() -> impl Strategy<Value = usize> {
    prop_oneof![1 => Just(0), 1 => Just(1), 1 => Just(100_000), 5 => 2..256usize]
}

fn coordinates() -> impl Strategy<Value = (f32, f32)> {
    let axis = || {
        prop_oneof![
            8 => (-200..601).prop_map(|value| value as f32),
            1 => Just(f32::MIN),
            1 => Just(f32::MAX),
        ]
    };
    (axis(), axis())
}

fn actions() -> impl Strategy<Value = Action> {
    let index = || prop_oneof![1 => Just(usize::MAX), 3 => 0..100_000usize];
    prop_oneof![
        index().prop_map(Action::Click),
        index().prop_map(Action::Shift),
        index().prop_map(Action::Toggle),
        any::<bool>().prop_map(Action::All),
        Just(Action::Clear),
        (coordinates(), coordinates(), any::<bool>())
            .prop_map(|(start, end, additive)| Action::Band(start, end, additive)),
    ]
}

fn pointer((x, y): (f32, f32)) -> Point<Pixels> {
    point(px(x), px(y))
}

fn fixture(total: usize, columns: usize, scroll: f32) -> Frame {
    Frame {
        bounds: Bounds::new(
            pointer((0., 0.)),
            size(px(columns as f32 * 40. + 14.), px(260.)),
        ),
        row: 20.,
        lane: 14.,
        content: total.div_ceil(columns) as f32 * 20.,
        scroll,
        listing: 1,
        total,
        columns,
        cell_width: 40.,
        grow: Default::default(),
        cell_origin: (0., 0.),
    }
}

fn band(frame: Frame, start: (f32, f32), additive: bool, selected: &[usize]) -> Band {
    let (x, y) = start;
    let anchor = (x, y + frame.scroll);
    Band {
        start: pointer(start),
        anchor,
        end: anchor,
        before: selected.to_vec(),
        before_lone: false,
        cursor: 0,
        active: true,
        modifiers: gpui::Modifiers {
            control: additive,
            ..gpui::Modifiers::none()
        },
        direction: 0.,
        last: None,
        cells: None,
        basis: None,
        pointer: pointer(start),
    }
}

fn check_rows(rows: &[usize], total: usize) -> Result<(), TestCaseError> {
    prop_assert!(rows.last().is_none_or(|row| *row < total));
    prop_assert!(rows.windows(2).all(|pair| pair[0] < pair[1]));
    Ok(())
}

proptest::proptest! {
    #![proptest_config(ProptestConfig {
        cases: 56,
        failure_persistence: None,
        rng_seed: RngSeed::Fixed(0),
        ..ProptestConfig::default()
    })]

    #[test]
    fn selection_stays_sorted_and_in_range(
        total in totals(),
        actions in proptest::collection::vec(actions(), 1..16),
    ) {
        let mut selection = Selection::default();
        let mut rows = Vec::new();
        let shown = Rows::default();
        let mut cursor = 0;

        let row = |index: usize| {
            if index == usize::MAX { total.saturating_sub(1) } else { index % total.max(1) }
        };

        for action in actions {
            match &action {
                Action::Click(index) if total > 0 => {
                    cursor = row(*index);
                    selection.only(&mut rows, cursor);
                    prop_assert_eq!(&rows[..], &[cursor]);
                }
                Action::Shift(index) if total > 0 => {
                    let next = row(*index);
                    selection.extend(&mut rows, cursor, next, None, &shown);
                    cursor = next;
                    let lower = selection.anchor.min(cursor);
                    let upper = selection.anchor.max(cursor);
                    let start = rows.partition_point(|index| *index < lower);
                    let end = rows.partition_point(|index| *index <= upper);
                    prop_assert_eq!(end - start, upper - lower + 1);
                }
                Action::Toggle(index) if total > 0 => {
                    cursor = row(*index);
                    let was_selected = rows.binary_search(&cursor).is_ok();
                    selection.toggle(&mut rows, cursor);
                    prop_assert_eq!(rows.binary_search(&cursor).is_ok(), !was_selected);
                }
                Action::All(invert) => {
                    let count = if *invert { total - rows.len() } else { total };
                    selection.all(&mut rows, total, None, *invert);
                    prop_assert_eq!(rows.len(), count);
                }
                Action::Clear => {
                    selection.clear(&mut rows);
                    prop_assert!(rows.is_empty());
                }
                Action::Band(start, end, additive) => {
                    let frame = fixture(total, 1, 0.);
                    let mut band = band(frame, *start, *additive, &rows);
                    band.pointer = pointer(*end);
                    update_band(frame, &mut band, &mut rows, None);
                    selection.changed(&rows);
                }
                Action::Click(_) | Action::Shift(_) | Action::Toggle(_) => {}
            }
            check_rows(&rows, total)?;
            prop_assert!(selection.anchor < total.max(1), "after {:?}", action);
            prop_assert_eq!(selection.snapshot.as_deref().unwrap_or_default(), &rows);
        }
    }

    #[test]
    fn band_updates_match_cell_intersections(
        total in 0..180usize,
        columns in 1..6usize,
        scroll in 0..400u16,
        start in coordinates(),
        ends in proptest::collection::vec(coordinates(), 1..12),
        additive in any::<bool>(),
        filtered in any::<bool>(),
    ) {
        let frame = fixture(total, columns, f32::from(scroll));
        let shown = filtered.then(|| (0..total).rev().filter(|row| row % 3 != 0).collect::<Vec<_>>());
        let drawn = shown.as_ref().map_or(total, Vec::len);
        let mut rows: Vec<_> = (0..total).step_by(7).collect();
        let mut band = band(frame, start, additive, &rows);
        for end in ends {
            band.pointer = pointer(end);
            update_band(frame, &mut band, &mut rows, shown.as_deref());
            check_rows(&rows, total)?;

            let x = end.0.clamp(0., f32::from(frame.bounds.size.width));
            let y = end.1.clamp(0., frame.viewport()) + frame.scroll;
            let (left, right) = (start.0.min(x), start.0.max(x));
            let start_y = start.1 + frame.scroll;
            let (top, bottom) = (start_y.min(y), start_y.max(y));
            let mut expected = if additive { band.before.clone() } else { Vec::new() };
            if left < right && top < bottom {
                expected.extend((0..drawn).filter_map(|view| {
                    let x = (view % columns) as f32 * frame.cell_width;
                    let y = (view / columns) as f32 * frame.row;
                    (left < x + frame.cell_width && right > x && top < y + frame.row && bottom > y)
                        .then(|| shown.as_ref().map_or(view, |shown| shown[view]))
                }));
            }
            expected.sort_unstable();
            expected.dedup();
            prop_assert_eq!(&rows, &expected, "pointer {:?}", end);
            prop_assert!(band.last.is_none_or(|row| row < total));
        }
    }
}
