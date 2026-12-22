use super::*;

// Every stat order over figures at the edges of their types, with ties, hidden names, folders and equal names.
#[test]
fn keyed_stat_orders_are_the_comparator_orders_row_for_row() {
    const ROWS: usize = 3_000;
    let births = [
        None,
        Some((i64::MIN, 0)),
        Some((-1, 999_999_999)),
        Some((0, 0)),
        Some((0, 1)),
        Some((1_787_790_401, 5)),
        Some((1_787_790_401, 6)),
        Some((i64::MAX, u32::MAX)),
    ];
    let sizes = [0, 1, 4096, u64::MAX];
    let dates = [i64::MIN, -1, 0, 1_787_790_401, i64::MAX];
    let mut l = Listing::new();
    let (mut stats, mut born) = (Vec::new(), Vec::new());
    for row in 0..ROWS {
        // A stride prime to every table length below mixes the figures.
        let mixed = row * 7919 % 10_007;
        let dot = if mixed % 3 == 0 { "." } else { "" };
        l.push(&format!("{dot}file_{}", mixed % 211), mixed % 5 == 0);
        stats.push(Stat {
            size: sizes[mixed % sizes.len()],
            mtime: dates[mixed % dates.len()],
        });
        born.push(births[mixed % births.len()]);
    }
    let walked = vec![None; ROWS];
    for by in [SortBy::Size, SortBy::Mtime, SortBy::Btime] {
        for desc in [false, true] {
            for hidden_last in [false, true] {
                assert!(
                    keyed(&l, &stats, &born, &walked, by, desc, hidden_last)
                        == compared(&l, &stats, &born, &walked, by, desc, hidden_last),
                    "{by:?}, desc {desc}, hidden last {hidden_last}"
                );
            }
        }
    }
}
