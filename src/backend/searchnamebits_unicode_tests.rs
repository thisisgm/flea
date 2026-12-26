use super::super::NameSlot;
use super::{Index, Matcher, Worker};
use crate::backend::searchindex::score_all;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

#[test]
fn name_bitmaps_filter_non_ascii_and_combining_queries_by_unknown_count() {
    let mut index = Index::new();
    for id in 0..1000 {
        assert!(index.push(format!("file_{id:04}.txt"), false));
    }
    let specials = [
        "cafe_plain.txt",
        "strase_plain.txt",
        "r\u{e9}sum\u{e9}_long.txt",
        "caf\u{e9}_long.txt",
        "\u{65e5}\u{672c}\u{8a9e}_long.txt",
        "\u{434}\u{430}\u{442}\u{44b}_long.txt",
        "stra\u{df}e_long.txt",
        "STRA\u{1e9e}E_long.txt",
        "\u{130}tem_long.txt",
        "k\u{131}sa_long.txt",
        "foo(1)_long.txt",
    ];
    for name in specials {
        assert!(index.push(name, false));
    }
    assert!(index.push(OsStr::from_bytes(b"bad_\xff_name_long.txt"), false));
    index.finish();
    // Every special except cafe_plain.txt and strase_plain.txt carries UNKNOWN, plus bad_\xff_name_long.txt.
    let unknown_names = specials.len() - 1;
    let mut worker = Worker::new();
    let mut slots = vec![NameSlot::default(); index.names.len()];

    for (step, (query, expected_scored)) in [
        ("r\u{e9}sum\u{e9}", unknown_names),
        ("\u{65e5}\u{672c}\u{8a9e}\u{6587}", unknown_names),
        ("\u{434}\u{430}\u{442}\u{44b}", unknown_names),
        ("re\u{301}sume", unknown_names),
        ("foo(1)", unknown_names),
        ("caf\u{e9}", unknown_names + 1),
        ("stra\u{df}e", unknown_names + 1),
    ]
    .into_iter()
    .enumerate()
    {
        let matcher = Matcher::new(query);
        let (scored, _) =
            worker.score_slots(&matcher, &index, 0, &mut slots, step as u32 + 1, &mut []);
        assert_eq!(scored, expected_scored, "query {query:?}");
    }
}

#[test]
fn unicode_bidirectional_edge_cases_match_unfiltered_scoring() {
    let mut index = Index::new();
    let paths: &[&[u8]] = &[
        b"cafe.txt",
        "caf\u{e9}.txt".as_bytes(),
        "cafe\u{301}.txt".as_bytes(),
        "r\u{e9}sum\u{e9}.pdf".as_bytes(),
        "re\u{301}sume\u{301}.pdf".as_bytes(),
        b"item_one.rs",
        "\u{130}tem_two.rs".as_bytes(),
        b"ITEM_THREE.rs",
        b"kisa.txt",
        "k\u{131}sa.txt".as_bytes(),
        b"strasse.txt",
        b"strase.txt",
        "stra\u{df}e.txt".as_bytes(),
        "STRA\u{1e9e}E.txt".as_bytes(),
        b"kelvin.txt",
        "\u{212a}elvin.txt".as_bytes(),
        "\u{65e5}\u{672c}\u{8a9e}\u{6587}.md".as_bytes(),
        "\u{434}\u{430}\u{442}\u{44b}.csv".as_bytes(),
        "dir/\u{130}tem/stra\u{df}e".as_bytes(),
        "dir/item/strasse".as_bytes(),
        "caf\u{e9}/report.txt".as_bytes(),
        b"cafe/report.txt",
        b"bad_\xff_file",
    ];
    for &path in paths {
        assert!(index.push(OsStr::from_bytes(path), false));
    }
    index.finish();
    let rows: Vec<u32> = (0..index.len() as u32).collect();
    for query in [
        "cafe",
        "caf\u{e9}",
        "cafe\u{301}",
        "r\u{e9}sum\u{e9}",
        "re\u{301}sume\u{301}",
        "item",
        "\u{130}tem",
        "ITEM",
        "kisa",
        "k\u{131}sa",
        "strasse",
        "strase",
        "stra\u{df}e",
        "STRA\u{1e9e}E",
        "kelvin",
        "\u{212a}elvin",
        "\u{65e5}\u{672c}\u{8a9e}\u{6587}",
        "\u{434}\u{430}\u{442}\u{44b}",
        "dir/item",
        "dir/\u{130}tem",
        "caf\u{e9}/rep",
        "cafe/rep",
    ] {
        let matcher = Matcher::new(query);
        let expected: Vec<_> = rows
            .iter()
            .filter_map(|&row| matcher.full(&index.raw(row as usize)).map(|s| (s, row)))
            .collect();
        let actual = score_all(&matcher, &rows, &index);
        assert_eq!(actual, expected, "query {query:?}");
    }
}

mod proptests {
    use super::*;
    use proptest::prelude::*;

    const NAME_PARTS: &[&str] = &[
        "a",
        "f",
        "e",
        "i",
        "I",
        "k",
        "s",
        "1",
        "_",
        ".",
        "-",
        "(",
        "\u{e9}",
        "e\u{301}",
        "\u{434}",
        "\u{65e5}",
        "\u{1f600}",
        "\u{212a}",
        "\u{130}",
        "\u{131}",
        "\u{df}",
        "\u{1e9e}",
    ];
    const QUERY_PARTS: &[&str] = &[
        "a",
        "f",
        "e",
        "i",
        "I",
        "k",
        "s",
        "1",
        "_",
        ".",
        "/",
        " ",
        "(",
        "\u{e9}",
        "e\u{301}",
        "\u{434}",
        "\u{65e5}",
        "\u{1f600}",
        "\u{212a}",
        "\u{130}",
        "\u{131}",
        "\u{df}",
        "\u{1e9e}",
    ];

    fn mixed_name() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            proptest::collection::vec(
                any::<u8>().prop_filter("non-nul non-slash", |&b| b != 0 && b != b'/'),
                1..20,
            ),
            proptest::collection::vec(proptest::sample::select(NAME_PARTS), 1..9)
                .prop_map(|parts| parts.concat().into_bytes()),
        ]
    }

    fn mixed_query() -> impl Strategy<Value = String> {
        proptest::collection::vec(proptest::sample::select(QUERY_PARTS), 1..12)
            .prop_map(|parts| parts.concat())
    }

    proptest! {
        #![proptest_config(crate::proptest_support::proptest_config())]

        #[test]
        fn filtered_scoring_equals_unfiltered_across_unicode_and_invalid_utf8(
            names in proptest::collection::vec(mixed_name(), 1..16),
            query in mixed_query(),
        ) {
            let mut index = Index::new();
            for (at, name) in names.iter().enumerate() {
                let mut path = format!("r{at}/").into_bytes();
                path.extend_from_slice(name);
                prop_assert!(index.push(OsStr::from_bytes(&path), false));
            }
            index.finish();
            let matcher = Matcher::new(&query);
            let strict = matcher.strict();
            let mut worker = Worker::new();
            for active in [&matcher, &strict] {
                worker.state.resize(active.needle.len());
                let expected: Vec<_> = (0..index.names.len() as u32)
                    .filter_map(|id| {
                        let (score, _) = worker.score_one(active, &index, id);
                        (score > 0).then_some((score, id))
                    })
                    .collect();
                for split in [false, true] {
                    let mut slots = vec![NameSlot::default(); index.names.len()];
                    let first = if split { &strict } else { active };
                    let _ = worker.score_slots(first, &index, 0, &mut slots, 1, &mut []);
                    if split {
                        worker.fill_slots(active, &index, 0, &mut slots, 1, &mut []);
                    }
                    let actual: Vec<_> = slots
                        .iter()
                        .enumerate()
                        .filter_map(|(id, slot)| {
                            let score = slot.current_score(1)?;
                            (score > 0).then_some((score, id as u32))
                        })
                        .collect();
                    prop_assert_eq!(
                        &actual,
                        &expected,
                        "name pass query {:?} budget {} split {}",
                        query,
                        active.budget,
                        split
                    );
                }
            }
            if !matcher.tokens.active() {
                let rows: Vec<u32> = (0..index.len() as u32).collect();
                let expected: Vec<_> = rows
                    .iter()
                    .filter_map(|&row| matcher.full(&index.raw(row as usize)).map(|s| (s, row)))
                    .collect();
                let actual = score_all(&matcher, &rows, &index);
                prop_assert_eq!(&actual, &expected, "full path query {:?}", query);
            }
        }
    }
}
