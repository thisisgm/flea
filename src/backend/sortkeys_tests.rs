use super::super::{name_order, sort_by_name, sort_compared};
use super::*;
use crate::backend::dirsize::Known;
use crate::backend::listing::Listing;
use crate::backend::meta::{PreStat, Stat};
use crate::backend::{mime, ordering};
use std::path::Path;

// A small xorshift, so every run checks the same names.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

const PARTS: [&str; 22] = [
    "a", "A", "b", "Z", "_", "-", " ", ".", "0", "00", "7", "07", "10", "010", "99999", "{",
    "\u{e9}", "\u{65e5}", "img", "IMG", "/", "!",
];

fn name(dice: &mut Dice) -> String {
    let mut name = String::new();
    for _ in 0..1 + dice.roll(9) {
        name.push_str(PARTS[dice.roll(PARTS.len())]);
    }
    if dice.roll(40) == 0 {
        name.push_str(&"1".repeat(250 + dice.roll(12)));
    }
    name
}

#[test]
fn a_decided_key_always_agrees_with_the_name_comparator() {
    let mut dice = Dice(0x5eed);
    let names: Vec<String> = (0..700).map(|_| name(&mut dice)).collect();
    for a in &names {
        for b in &names {
            for desc in [false, true] {
                let keys = [a, b].map(|name| name_key(name.as_bytes(), 0, desc));
                let decided = keys[0].cmp(&keys[1]);
                let exact = name_order(a.as_bytes(), b.as_bytes());
                let exact = if desc { exact.reverse() } else { exact };
                assert!(
                    decided == Ordering::Equal || decided == exact,
                    "{a:?} against {b:?}, desc {desc}"
                );
            }
        }
    }
}

fn listing(rows: usize, prefix: &str) -> Listing {
    let mut dice = Dice(0xf1ea);
    let mut listing = Listing::new();
    for _ in 0..rows {
        let name = format!("{prefix}{}", name(&mut dice));
        listing.push(&name, dice.roll(5) == 0);
    }
    listing
}

// Equal names keep their first order, so the comparison is by arena offset and not by text.
fn offsets(listing: &Listing) -> Vec<u32> {
    listing.spans.iter().map(|span| span.off).collect()
}

#[test]
fn keyed_name_order_is_the_comparator_order_row_for_row() {
    for (rows, prefix) in [
        (KEYED_ROWS, ""),
        (PARALLEL_ROWS + 3, ""),
        (PARALLEL_ROWS * 2 + 1, "Holiday 2026 "),
    ] {
        let source = listing(rows, prefix);
        for desc in [false, true] {
            for hidden_last in [false, true] {
                let (mut keyed, mut compared) = (source.clone(), source.clone());
                sort_by_name(&mut keyed, desc, hidden_last);
                sort_compared(&mut compared, desc, hidden_last);
                assert!(
                    offsets(&keyed) == offsets(&compared),
                    "{rows} rows, desc {desc}, hidden last {hidden_last}"
                );
            }
        }
    }
}

#[test]
fn a_shared_prefix_never_ends_inside_a_number() {
    let shared = |names: &[&str]| shared_prefix(names.iter().map(|name| name.as_bytes()));
    assert_eq!(shared(&["IMG_2026_001", "IMG_2026_002"]), "IMG_2026_".len());
    assert_eq!(shared(&["IMG_19", "IMG_12"]), "IMG_".len());
    assert_eq!(shared(&["same", "same"]), 4);
    assert_eq!(shared(&["a", "b"]), 0);
    assert_eq!(shared(&[]), 0);
}

/// A list's shape by name, and the name it gives a row.
type Shape = (&'static str, fn(usize) -> String);

// Equal names in every chunk and a list already in order are where a cut between chunks could swap rows.
#[test]
fn chunks_of_equal_and_ordered_names_merge_in_the_comparator_order() {
    let rows = PARALLEL_ROWS + 77;
    let shapes: [Shape; 4] = [
        ("one name", |_| "same.txt".into()),
        ("three names", |row| format!("n{}", row % 3)),
        ("in order", |row| format!("file{row:06}.dat")),
        ("reversed", |row| format!("file{:06}.dat", 900_000 - row)),
    ];
    for (shape, name) in shapes {
        let mut source = Listing::new();
        for row in 0..rows {
            source.push(&name(row), row % 7 == 0);
        }
        for desc in [false, true] {
            let (mut keyed, mut compared) = (source.clone(), source.clone());
            sort_by_name(&mut keyed, desc, false);
            sort_compared(&mut compared, desc, false);
            assert!(
                offsets(&keyed) == offsets(&compared),
                "{shape}, desc {desc}"
            );
        }
    }
}

#[test]
fn long_prefix_with_same_rank_outlier_and_mixed_case_matches_comparator() {
    let mut dice = Dice(0x9988_7766_5544_3322);
    let mut source = Listing::new();
    source.push("README.md", false);
    source.push(".DS_Store", false);
    source.push("thumbs", true);
    for i in 0..PARALLEL_ROWS + 123 {
        let id = dice.roll(200_000);
        let head = if i % 5 == 0 {
            "holiday_2026_dsc_"
        } else {
            "Holiday_2026_DSC_"
        };
        // Include deliberate duplicates to verify stability across tie-run re-keying.
        let suffix = if i % 17 == 0 { 42 } else { id };
        source.push(&format!("{head}{suffix:07}.jpg"), false);
    }
    for desc in [false, true] {
        for hidden_last in [false, true] {
            let (mut keyed, mut compared) = (source.clone(), source.clone());
            sort_by_name(&mut keyed, desc, hidden_last);
            sort_compared(&mut compared, desc, hidden_last);
            assert!(
                offsets(&keyed) == offsets(&compared),
                "desc {desc}, hidden_last {hidden_last}"
            );
        }
    }
}

#[test]
fn long_serial_numbers_keep_comparator_order_when_rekeying_cannot_advance() {
    let mut dice = Dice(0x1099);
    let mut source = Listing::new();
    for _ in 0..100_003 {
        let id = dice.roll(50_000);
        source.push(&format!("89012345678901{id:07}.pdf"), false);
    }
    for desc in [false, true] {
        let (mut keyed, mut compared) = (source.clone(), source.clone());
        sort_by_name(&mut keyed, desc, false);
        sort_compared(&mut compared, desc, false);
        assert!(offsets(&keyed) == offsets(&compared), "desc {desc}");
    }
}

#[test]
fn batched_ties_keep_comparator_order_for_name_and_tied_metadata() {
    let shapes: [(usize, Shape); 4] = [
        (
            25_000,
            ("ten serial batches", |id| {
                format!("89012345678{:02}{:09}.pdf", id / 2500, id % 2500 / 2)
            }),
        ),
        (
            45_000,
            ("large and small serial batches", |id| {
                let batch = (id / 2500).min(9);
                format!("89012345678{batch:02}{:09}.pdf", id / 2)
            }),
        ),
        (
            25_000,
            ("timestamps 1 us apart", |id| {
                format!("{}.log", 1_766_966_400_000_000_000u64 + id as u64 * 997)
            }),
        ),
        (
            25_000,
            ("timestamps 10 us apart", |id| {
                format!("{}.log", 1_766_966_400_000_000_000u64 + id as u64 * 9_973)
            }),
        ),
    ];
    let db = mime::Db::load();
    let known = Known::new();
    for (rows, (shape, name)) in shapes {
        let mut source = Listing::new();
        for row in 0..rows {
            let id = row * 7919 % rows;
            source.push(&name(id - usize::from(id % 17 == 1)), false);
        }
        let stats = vec![
            Stat {
                size: 4096,
                mtime: 5
            };
            rows
        ];
        let born = vec![Some((5, 0)); rows];
        for desc in [false, true] {
            let mut compared = source.clone();
            sort_compared(&mut compared, desc, false);
            let expected = offsets(&compared);
            for (by, prepared) in [
                ("name", PreStat::None),
                ("size", PreStat::Stats(&stats)),
                ("mtime", PreStat::Stats(&stats)),
                ("btime", PreStat::Born(&born)),
                ("kind", PreStat::None),
            ] {
                let request = ordering::Request::parse(&format!(
                    r#"{{"c":"list","by":"{by}","desc":{desc},"folderSize":"items"}}"#
                ))
                .unwrap();
                let mut ordered = source.clone();
                ordering::request_known_prepared(
                    &mut ordered,
                    Path::new("."),
                    &db,
                    &request,
                    &known,
                    prepared,
                )
                .unwrap();
                assert!(
                    offsets(&ordered) == expected,
                    "{shape}, by {by}, desc {desc}"
                );
            }
        }
    }
}

#[test]
fn refinement_shares_subthreshold_runs_only_at_the_combined_threshold() {
    let caller = std::thread::current().id();
    for rows in [PARALLEL_ROWS - 1, PARALLEL_ROWS] {
        let mid = rows / 2;
        let runs = vec![
            (0, mid),
            (mid + 1, rows + 1),
            (rows + 1, rows + 1 + PARALLEL_ROWS),
        ];
        let mut slice = vec![0; rows + 1 + PARALLEL_ROWS];
        let threads = std::sync::Mutex::new(Vec::new());
        refine_runs(&mut slice, runs, |run| {
            threads
                .lock()
                .unwrap()
                .push((run.len(), std::thread::current().id()));
            run.fill(1);
        });
        let threads = threads.into_inner().unwrap();
        assert_eq!(threads.len(), 3);
        assert!(threads.contains(&(PARALLEL_ROWS, caller)));
        assert_eq!(
            threads
                .iter()
                .filter(|(_, thread)| *thread != caller)
                .count(),
            workers(rows).min(2) - 1,
        );
        assert_eq!(slice[mid], 0);
        assert_eq!(
            slice.iter().filter(|&&row| row == 1).count(),
            slice.len() - 1
        );
    }
}

#[test]
fn sort_into_grows_and_reuses_output_on_both_merge_paths() {
    let rows = PARALLEL_ROWS + 3;
    for first_reversed in [true, false] {
        for mut out in [Vec::new(), Vec::with_capacity(rows + 64)] {
            for reversed in [first_reversed, !first_reversed] {
                let expected = |row| if reversed { rows - 1 - row } else { row };
                let large = sort_into(
                    rows,
                    |row| row as u32,
                    |row| (0, expected(row) as u64),
                    &|_, _| Ordering::Equal,
                    &mut out,
                );
                assert!(large.is_empty());
                assert_eq!(out.len(), rows);
                assert!(out
                    .iter()
                    .enumerate()
                    .all(|(i, &row)| row as usize == expected(i)));
            }
        }
    }
}
