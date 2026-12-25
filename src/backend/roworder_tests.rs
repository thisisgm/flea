use super::*;
use crate::backend::ordering::ordered;
use crate::backend::sort::COMPARED;
use crate::backend::sortkey::SortKey;
use std::path::Path;

// Names in a scattered order with ten extensions.
fn listing(rows: usize) -> Listing {
    let ends = [
        "txt", "png", "rs", "pdf", "mp4", "json", "md", "gz", "py", "jpg",
    ];
    let mut listing = Listing::new();
    for row in 0..rows {
        listing.push(
            &format!("item_{:05}.{}", row * 7919 % rows, ends[row % 10]),
            false,
        );
    }
    listing
}

// A random order ranks by a 64-bit hash, and a birth time is the widest figure at 97 bits.
#[test]
fn figures_of_every_width_order_before_names() {
    let source = listing(700);
    for bits in [0, 1, 7, 8, 63, 64, 96, 97] {
        let top = (1u128 << bits) - 1;
        let choices = [0, 1, top / 2, top.saturating_sub(1), top];
        let figure = |row: usize| choices[row * 31 % 5].min(top);
        let part = |row: usize| (row % 8) as u8;
        for desc in [false, true] {
            let got = order(&source, desc, part, figure, None);
            let mut want: Vec<u32> = (0..source.len() as u32).collect();
            want.sort_by(|&a, &b| {
                let (a, b) = (a as usize, b as usize);
                let names = name_order(source.name(a).as_bytes(), source.name(b).as_bytes());
                let order = figure(a).cmp(&figure(b)).then(names);
                part(a).cmp(&part(b)).then(directed(order, desc))
            });
            assert!(got == want, "{bits} bits, desc {desc}");
        }
    }
}

// Few enough rows to stay on this thread, whose comparisons are counted.
#[test]
fn a_large_sort_compares_strings_only_to_break_ties() {
    let db = Db::from_str("50:image/png:*.png\n50:text/plain:*.txt\n");
    let source = listing(10_000);
    let mut mixed = Listing::new();
    let ends = [
        "txt", "png", "rs", "pdf", "mp4", "json", "md", "gz", "py", "jpg",
    ];
    for row in 0..10_000 {
        mixed.push(
            &format!("item_{:05}.{}", row * 7919 % 10_000, ends[row % 10]),
            row % 5 == 0,
        );
    }
    for (by, folders, groups, source) in [
        ("kind", true, false, &source),
        ("kind", false, false, &mixed),
        ("extension", true, false, &source),
        ("extension", false, false, &mixed),
        ("name", true, true, &source),
        ("name", false, false, &source),
    ] {
        let mut l = source.clone();
        COMPARED.set(0);
        let key = SortKey { by, desc: false };
        ordered(
            &mut l,
            Path::new("/nonexistent"),
            &db,
            key,
            folders,
            groups,
            false,
        )
        .unwrap();
        let compared = COMPARED.get();
        assert!(
            compared < 100,
            "{by}: {compared} string comparisons for 10000 rows"
        );
    }
}
