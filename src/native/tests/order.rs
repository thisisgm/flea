//! What each order puts first.
use crate::native::listing::{Listing, Order, SortBy};

#[test]
fn a_listing_sorts_as_its_comparison_says() {
    let mut rows = Listing::default();
    for (name, dir, size, mtime) in [
        ("beta-long-name-2", false, 5, 30),
        ("Beta-long-name-10", false, 9, 10),
        ("alpha", true, 0, 20),
        ("a", false, 5, -4),
        ("ALPHA.rs", false, 1, 40),
        ("zeta", true, 0, 5),
        ("abc", false, 7, 1),
    ] {
        rows.push(name, dir, size, mtime);
    }
    let mut order = |by, desc, dirs_first| {
        rows.sort(Order {
            by,
            desc,
            dirs_first,
        });
        rows.names().map(String::from).collect::<Vec<_>>().join(" ")
    };
    let sorted = order(SortBy::Name, false, true);
    assert_eq!(
        sorted,
        "alpha zeta a abc ALPHA.rs Beta-long-name-10 beta-long-name-2"
    );
    assert_eq!(
        order(SortBy::Name, true, true),
        "zeta alpha beta-long-name-2 Beta-long-name-10 ALPHA.rs abc a"
    );
    assert_eq!(
        order(SortBy::Name, false, false),
        "a abc alpha ALPHA.rs Beta-long-name-10 beta-long-name-2 zeta"
    );
    assert_eq!(
        order(SortBy::Size, false, true),
        "alpha zeta ALPHA.rs a beta-long-name-2 abc Beta-long-name-10"
    );
    assert_eq!(
        order(SortBy::Mtime, false, true),
        "zeta alpha a abc Beta-long-name-10 beta-long-name-2 ALPHA.rs"
    );
    assert_eq!(
        order(SortBy::Kind, false, true),
        "alpha zeta a abc Beta-long-name-10 beta-long-name-2 ALPHA.rs"
    );
}

/// A shared start is skipped by the keys, and one name may be all of it.
#[test]
fn names_that_start_alike_still_sort() {
    let mut rows = Listing::default();
    for name in [
        "IMG_20261228_b",
        "img_20261228_a",
        "IMG_20261228_",
        "IMG_20261228_\u{e9}",
        "Img_20261228_B2",
    ] {
        rows.push(name, false, 0, 0);
    }
    rows.sort(Order::default());
    let sorted: Vec<&str> = rows.names().collect();
    assert_eq!(
        sorted,
        [
            "IMG_20261228_",
            "img_20261228_a",
            "IMG_20261228_b",
            "Img_20261228_B2",
            "IMG_20261228_\u{e9}"
        ]
    );
    Listing::default().sort(Order::default());
}

#[test]
fn append_and_flip_preserve_order() {
    let mut a = Listing::default();
    a.push("dir_b", true, 0, 1);
    a.push("file_c.txt", false, 30, 1);
    let mut b = Listing::default();
    b.push("dir_a", true, 0, 2);
    b.push("file_a.txt", false, 10, 2);
    b.push("file_b.txt", false, 20, 3);
    a.append(&mut b);
    assert_eq!(b.len(), 0);
    assert_eq!(a.len(), 5);

    a.sort(Order {
        by: SortBy::Name,
        desc: false,
        dirs_first: true,
    });
    assert_eq!(
        a.names().collect::<Vec<_>>(),
        ["dir_a", "dir_b", "file_a.txt", "file_b.txt", "file_c.txt"]
    );
    // Flipping desc reverses each group in place, keeping dirs first.
    a.sort(Order {
        by: SortBy::Name,
        desc: true,
        dirs_first: true,
    });
    assert_eq!(
        a.names().collect::<Vec<_>>(),
        ["dir_b", "dir_a", "file_c.txt", "file_b.txt", "file_a.txt"]
    );
    // Repeat sort is a no-op.
    a.sort(Order {
        by: SortBy::Name,
        desc: true,
        dirs_first: true,
    });
    assert_eq!(
        a.names().collect::<Vec<_>>(),
        ["dir_b", "dir_a", "file_c.txt", "file_b.txt", "file_a.txt"]
    );
}

#[test]
fn outlier_file_does_not_break_tie_run_sorting() {
    let mut rows = Listing::default();
    rows.push("README.md", false, 10, 1);
    for name in [
        "IMG_20261228_000010.jpg",
        "img_20261228_000002.jpg",
        "IMG_20261228_000001.jpg",
        "IMG_20261228_000001.JPG",
        "IMG_20261228_000003.jpg",
        "IMG_20261228_000004.jpg",
        "IMG_20261228_000005.jpg",
        "IMG_20261228_000006.jpg",
        "IMG_20261228_000007.jpg",
        "IMG_20261228_000008.jpg",
        "IMG_20261228_000009.jpg",
    ] {
        rows.push(name, false, 4096, 100);
    }
    rows.sort(Order::default());
    let by_name: Vec<&str> = rows.names().collect();
    assert_eq!(by_name[0], "IMG_20261228_000001.JPG");
    assert_eq!(by_name[1], "IMG_20261228_000001.jpg");
    assert_eq!(by_name[2], "img_20261228_000002.jpg");
    assert_eq!(by_name[10], "IMG_20261228_000010.jpg");
    assert_eq!(by_name[11], "README.md");

    rows.sort(Order {
        by: SortBy::Size,
        desc: false,
        dirs_first: true,
    });
    let by_size: Vec<&str> = rows.names().collect();
    assert_eq!(by_size[0], "README.md");
    assert_eq!(by_size[1], "IMG_20261228_000001.JPG");
    assert_eq!(by_size[2], "IMG_20261228_000001.jpg");
    assert_eq!(by_size[11], "IMG_20261228_000010.jpg");
}

#[test]
#[ignore = "a timing, run by hand"]
fn time_sorts() {
    let mut rows = Listing::default();
    for at in 0..20_000usize {
        rows.push(
            &format!("File {:05} report.txt", at * 7919 % 20_000),
            false,
            (at * 31 % 977) as u64,
            0,
        );
    }
    let mut times = [SortBy::Size, SortBy::Name].map(|by| (by, Vec::new()));
    for _ in 0..41 {
        for (by, took) in &mut times {
            let started = std::time::Instant::now();
            rows.sort(Order {
                by: *by,
                ..Order::default()
            });
            took.push(started.elapsed());
        }
    }
    for (by, mut took) in times {
        took.sort();
        println!("{by:?} {:?}", took[20]);
    }
}
