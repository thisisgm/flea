use super::*;
use crate::backend::listing::Listing;

fn sample() -> Listing {
    let mut l = Listing::new();
    l.push("zebra.txt", false);
    l.push("alpha.txt", false);
    l.push("zzz-dir", true);
    l.push("aaa-dir", true);
    l
}

#[test]
fn directories_come_first_then_name_order() {
    let mut l = sample();
    sort_by_name(&mut l, false, false);
    assert_eq!(l.name(0), "aaa-dir");
    assert_eq!(l.name(1), "zzz-dir");
    assert_eq!(l.name(2), "alpha.txt");
    assert_eq!(l.name(3), "zebra.txt");
}

#[test]
fn descending_reverses_names_but_keeps_directories_first() {
    let mut l = sample();
    sort_by_name(&mut l, true, false);
    assert_eq!(l.name(0), "zzz-dir");
    assert_eq!(l.name(1), "aaa-dir");
    assert_eq!(l.name(2), "zebra.txt");
    assert_eq!(l.name(3), "alpha.txt");
}

#[test]
fn sorting_an_empty_listing_does_not_panic() {
    let mut l = Listing::new();
    sort_by_name(&mut l, false, false);
    assert_eq!(l.len(), 0);
}

// A mark reading Kind over a name-ordered listing would be a lie, so an unknown key is Err, never Name.
#[test]
fn the_three_orders_parse_and_every_other_key_is_refused_by_one_sentence() {
    assert!(matches!(parse_sort_by("name"), Ok(SortBy::Name)));
    assert!(matches!(parse_sort_by("size"), Ok(SortBy::Size)));
    assert!(matches!(parse_sort_by("mtime"), Ok(SortBy::Mtime)));
    assert!(matches!(parse_sort_by("btime"), Ok(SortBy::Btime)));
    // The two header columns that are not orders, the empty key a missing by parses to, and the
    // wrong case, because the key is the wire's own spelling.
    for key in ["kind", "mode", "", "Name"] {
        assert_eq!(
            parse_sort_by(key).err(),
            Some("no such sort key; send name, size, mtime or btime"),
            "key {:?}",
            key
        );
    }
}

#[test]
fn sort_listing_routes_name_to_the_phase_one_order_and_never_stats() {
    let mut l = sample();
    // A base that does not exist: name order never looks at it, so nothing here can fail.
    let (pass, _, _) = sort_listing(
        &mut l,
        Path::new("/definitely/not/here"),
        SortBy::Name,
        true,
        false,
        &Known::new(),
    );
    assert_eq!(pass, 0.0, "name pays no metadata pass");
    assert_eq!(l.name(0), "zzz-dir");
    assert_eq!(l.name(3), "alpha.txt");
}

// Every edge case section 9 enumerated, exercised rather than remembered. The helper sorts a
// flat list of names so a case reads as the order it asserts.
fn ordered(names: &[&str]) -> Vec<String> {
    let mut l = Listing::new();
    for n in names {
        l.push(n, false);
    }
    sort_by_name(&mut l, false, false);
    (0..l.len()).map(|i| l.name(i).to_string()).collect()
}

#[test]
fn a_digit_run_compares_by_value_and_not_by_byte() {
    assert_eq!(
        ordered(&["file_10", "file_2", "file_11", "file_1"]),
        vec!["file_1", "file_2", "file_10", "file_11"]
    );
    // Digits leading the name, and several runs in one name.
    assert_eq!(
        ordered(&["10file", "2file", "1file"]),
        vec!["1file", "2file", "10file"]
    );
    assert_eq!(
        ordered(&["v1.2.10", "v1.2.9", "v1.10.0"]),
        vec!["v1.2.9", "v1.2.10", "v1.10.0"]
    );
}

#[test]
fn letters_compare_case_insensitively_and_do_not_form_an_upper_case_block() {
    assert_eq!(ordered(&["b", "A", "a", "B"]), vec!["A", "a", "B", "b"]);
    // The byte compare this replaces put every capital first, so README led the listing.
    assert_eq!(
        ordered(&["apple.txt", "Banana.txt", "README"]),
        vec!["apple.txt", "Banana.txt", "README"]
    );
}

#[test]
fn leading_zeros_do_not_change_a_value_and_the_tie_is_still_total() {
    // Numerically equal, so the raw bytes decide, and they decide the same way every run.
    let once = ordered(&["file_1", "file_01", "file_001"]);
    let again = ordered(&["file_001", "file_1", "file_01"]);
    assert_eq!(
        once, again,
        "the same names must produce the same listing whatever readdir said"
    );
    assert_eq!(once, vec!["file_001", "file_01", "file_1"]);
    assert_eq!(ordered(&["README", "readme"]), vec!["README", "readme"]);
    assert_eq!(ordered(&["readme", "README"]), vec!["README", "readme"]);
}

#[test]
fn a_digit_run_longer_than_any_integer_still_compares() {
    // 40 digits, which overflows u64 and u128 both, so a parsing comparator answers wrongly.
    let big = format!("f{}", "9".repeat(40));
    let bigger = format!("f{}", "9".repeat(41));
    let padded = format!("f{}{}", "0".repeat(30), "9".repeat(40));
    assert_eq!(
        ordered(&[&bigger, &big]),
        vec![big.clone(), bigger.clone()],
        "more significant digits is the larger number"
    );
    // Thirty leading zeros are worth nothing, so this is the same value as big.
    let pair = ordered(&[&padded, &big]);
    assert_eq!(pair.len(), 2);
    assert!(pair.contains(&big) && pair.contains(&padded));
}

#[test]
fn names_with_no_digits_only_digits_and_a_leading_dot_all_order() {
    assert_eq!(ordered(&["zebra", "apple"]), vec!["apple", "zebra"]);
    assert_eq!(ordered(&["10", "9", "1"]), vec!["1", "9", "10"]);
    // A dot is 0x2e, below every digit and letter, so dotfiles lead exactly as they did.
    assert_eq!(ordered(&[".b", "a", ".a"]), vec![".a", ".b", "a"]);
}

// Hidden files last: a dotfile follows every visible entry in both directions with folders first kept.
#[test]
fn hidden_last_keeps_dotfiles_after_visible_with_folders_first_on_and_off() {
    fn placed(names: &[(&str, bool)], desc: bool, hidden_last: bool) -> Vec<String> {
        let mut l = Listing::new();
        for (n, dir) in names {
            l.push(n, *dir);
        }
        sort_by_name(&mut l, desc, hidden_last);
        (0..l.len()).map(|i| l.name(i).to_string()).collect()
    }
    // Pushed in an order that is none of the answers.
    let names = [
        ("notes.md", false),
        (".bashrc", false),
        ("Work", true),
        (".cache", true),
        ("apple.txt", false),
    ];
    assert_eq!(
        placed(&names, false, false),
        vec![".cache", "Work", ".bashrc", "apple.txt", "notes.md"]
    );
    assert_eq!(
        placed(&names, false, true),
        vec!["Work", "apple.txt", "notes.md", ".cache", ".bashrc"]
    );
    // Descending reverses inside each block while folders still lead it.
    assert_eq!(
        placed(&names, true, true),
        vec!["Work", "notes.md", "apple.txt", ".cache", ".bashrc"]
    );
    // A dot alone is still hidden, and an empty listing stays empty either way.
    let mut l = Listing::new();
    l.push(".", false);
    l.push("a", false);
    sort_by_name(&mut l, false, true);
    assert_eq!((l.name(0), l.name(1)), ("a", "."));
    let mut empty = Listing::new();
    sort_by_name(&mut empty, false, true);
    assert_eq!(empty.len(), 0);
}

// A name that is not UTF-8 reaches this comparator as its exact text, see src/bytename.rs. What
// this pins is a multi-byte UTF-8 name: above ASCII there is no case folding and no collation,
// which is exactly what the comparator's corner tag promises.
#[test]
fn a_name_above_ascii_orders_by_code_point_and_sorts_after_every_ascii_letter() {
    assert_eq!(
        ordered(&["\u{e9}clair.txt", "apple.txt", "Zebra.txt"]),
        vec!["apple.txt", "Zebra.txt", "\u{e9}clair.txt"]
    );
    // Same base letter, different case, and no collation joins them: e is ASCII and is folded,
    // the accented one is two bytes starting 0xc3 and is not.
    assert_eq!(ordered(&["\u{e9}", "E", "e"]), vec!["E", "e", "\u{e9}"]);
}

#[test]
fn descending_is_the_exact_reverse_including_the_tie_break() {
    let names = ["file_2", "file_10", "README", "readme", "apple"];
    let mut asc = Listing::new();
    let mut desc = Listing::new();
    for n in names {
        asc.push(n, false);
        desc.push(n, false);
    }
    sort_by_name(&mut asc, false, false);
    sort_by_name(&mut desc, true, false);
    let up: Vec<String> = (0..asc.len()).map(|i| asc.name(i).to_string()).collect();
    let mut down: Vec<String> = (0..desc.len()).map(|i| desc.name(i).to_string()).collect();
    down.reverse();
    assert_eq!(up, down);
}

#[test]
fn extension_reads_the_last_dot_of_the_base_name() {
    assert_eq!(extension("clip.mp4"), Some("mp4"));
    assert_eq!(extension("a.tar.gz"), Some("gz"));
    assert_eq!(extension("Makefile"), None);
    assert_eq!(extension(".bashrc"), None);
    assert_eq!(extension("foo."), None);
    assert_eq!(extension("v1.2/notes.txt"), Some("txt"));
    assert_eq!(extension("v1.2/notes"), None);
    assert_eq!(cmp_extension("a.lrf", "b.mp4"), std::cmp::Ordering::Less);
    assert_eq!(cmp_extension("README", "a.lrf"), std::cmp::Ordering::Less);
}

#[test]
fn kind_breaks_ties_by_extension_then_name() {
    use crate::backend::mime::Db;
    use crate::backend::ordering::ordered;
    let d = crate::backend::testdir::TestDir::new("kind-ext");
    let db = Db::from_str(
        "50:video/mp4:*.mp4\n50:video/mp4:*.lrf\n50:video/mp4:README\n50:video/mp4:.bashrc\n",
    );
    let pushed = || {
        let mut l = Listing::new();
        for n in ["b.MP4", "a.lrf", "c.LRF", "README", ".bashrc", "z.mp4"] {
            l.push(n, false);
        }
        l
    };
    let names = |l: &Listing| {
        (0..l.len())
            .map(|i| l.name(i).to_string())
            .collect::<Vec<_>>()
    };
    let mut asc = pushed();
    ordered(
        &mut asc,
        d.path(),
        &db,
        crate::backend::sortkey::SortKey {
            by: "kind",
            desc: false,
        },
        true,
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        names(&asc),
        [".bashrc", "README", "a.lrf", "c.LRF", "b.MP4", "z.mp4"]
    );
    let mut desc = pushed();
    ordered(
        &mut desc,
        d.path(),
        &db,
        crate::backend::sortkey::SortKey {
            by: "kind",
            desc: true,
        },
        true,
        false,
        false,
    )
    .unwrap();
    let mut rev = names(&asc);
    rev.reverse();
    assert_eq!(names(&desc), rev);
    let mut f = pushed();
    f.push("zebra", true);
    ordered(
        &mut f,
        d.path(),
        &db,
        crate::backend::sortkey::SortKey {
            by: "kind",
            desc: false,
        },
        true,
        false,
        false,
    )
    .unwrap();
    assert_eq!(f.name(0), "zebra");
}

#[test]
fn name_sort_matches_finder_order_for_every_rotation() {
    let mut names = vec![
        "A", "a", "file_001", "file_01", "file_1", "file_10", "file_2",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    names.extend((0..64).map(|i| format!("File_{i:02}.txt")));
    let mut expected = names.clone();
    expected.sort_by(|a, b| name_order(a.as_bytes(), b.as_bytes()));
    assert_eq!(&expected[..2], ["A", "a"]);
    assert!(expected
        .windows(2)
        .all(|pair| { name_order(pair[0].as_bytes(), pair[1].as_bytes()) == Ordering::Less }));
    for _ in 0..names.len() {
        let input: Vec<&str> = names.iter().map(String::as_str).collect();
        assert_eq!(ordered(&input), expected);
        names.rotate_left(1);
    }
}

#[test]
fn gio_name_sort_preserves_input_order_of_equal_names() {
    use crate::backend::listing::GioMeta;
    let mut l = Listing::new();
    let mut seq = 0u64;
    for i in 0..32u64 {
        for (name, tag) in [
            ("z.txt", 1000 + i),
            ("same.txt", {
                let id = seq;
                seq += 1;
                id
            }),
            ("a.txt", 2000 + i),
            ("same.txt", {
                let id = seq;
                seq += 1;
                id
            }),
        ] {
            let idx = l.push_entry(name, false, false).unwrap();
            let off = l.spans[idx].off;
            l.gio_meta.push(GioMeta {
                name_off: off,
                mode: 0o100644,
                size: tag,
                mtime: 0,
            });
        }
    }
    sort_by_name(&mut l, false, false);
    let same_sizes: Vec<u64> = (0..l.len())
        .filter(|&i| l.name(i) == "same.txt")
        .map(|i| l.gio_for(i).unwrap().size)
        .collect();
    assert_eq!(same_sizes, (0..64).collect::<Vec<u64>>());
}
