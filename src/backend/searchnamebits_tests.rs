use super::super::{NameSlot, QueryScratch, Rows, PARALLEL_SCORE_AT};
use super::{Index, Matcher, Worker};
use crate::backend::searchmatch::{EXACT, NAME, PREFIX, TYPO, TYPO_EDIT};
use crate::backend::searchnames::GROUP_NAMES;
use crate::backend::testdir::TestDir;
use std::path::Path;

#[test]
fn name_bitmaps_match_unfiltered_scoring_before_and_after_live_patch() {
    let mut index = Index::new();
    for len in 1..=5 {
        for mut number in 0..3u32.pow(len) {
            let name: String = (0..len)
                .map(|_| {
                    let letter = char::from(b'a' + (number % 3) as u8);
                    number /= 3;
                    letter
                })
                .collect();
            assert!(index.push(name, false));
        }
    }
    for (name, dir) in [
        ("late", true),
        ("render_frame.rs", false),
        ("abcd", false),
        ("ab.cd", false),
        ("abc!", false),
        ("abcdefgh", false),
        ("\u{212a}elvin", false),
        ("caf\u{e9}", false),
    ] {
        assert!(index.push(name, dir));
    }
    index.finish();

    let root = TestDir::new("search-name-bitmap-patch");
    let mut worker = Worker::new();
    let mut slots = Vec::new();
    let mut generation = 0;
    for patched in [false, true] {
        if patched {
            root.dir("late");
            // Append past another 64-name boundary, including an UNKNOWN filename.
            for id in 0..65 {
                root.file(&format!("late/livezebra-{id:03}.txt"), "");
            }
            root.file("late/\u{212a}nit", "");
            assert!(index.patch_dir(root.path(), Path::new("late"), false, "local"));
        }
        slots.resize(index.names.len(), NameSlot::default());
        for (query, budget, witness) in [
            ("abc", 0, Some(("abc", EXACT))),
            ("RE", 0, Some(("render_frame.rs", PREFIX))),
            ("rnd", 0, Some(("render_frame.rs", NAME - 100_000))),
            ("xbcd", 1, Some(("abcd", TYPO - TYPO_EDIT))),
            ("acbd", 1, Some(("abcd", TYPO - TYPO_EDIT))),
            ("xxcdefgh", 2, Some(("abcdefgh", TYPO - 2 * TYPO_EDIT))),
            ("xycdefgh", 2, Some(("abcdefgh", TYPO - 2 * TYPO_EDIT))),
            (
                "xender_frame",
                2,
                Some(("render_frame.rs", TYPO - TYPO_EDIT)),
            ),
            ("aaaa", 1, None),
            ("abcd-1", 1, None),
            ("abc!", 0, Some(("abc!", EXACT))),
            ("kel", 0, Some(("\u{212a}elvin", PREFIX))),
            ("caf\u{e9}", 1, Some(("caf\u{e9}", EXACT))),
            ("\u{212a}el", 0, Some(("\u{212a}elvin", PREFIX))),
            ("liv", 0, None),
            ("xivezebra-064.txt", 2, None),
            ("kni", 0, None),
        ] {
            let matcher = Matcher::new(query);
            assert_eq!(matcher.budget, budget, "{query:?}");
            worker.state.resize(matcher.needle.len());
            let expected: Vec<_> = (0..index.names.len() as u32)
                .filter_map(|id| {
                    let (score, _) = worker.score_one(&matcher, &index, id);
                    (score > 0).then_some((score, id))
                })
                .collect();
            if let Some((name, minimum)) = witness {
                assert!(
                    expected.iter().any(|&(score, id)| {
                        score >= minimum && index.names.get(id) == name.as_bytes()
                    }),
                    "{query:?} must match {name}"
                );
            }
            if patched && matches!(query, "liv" | "xivezebra-064.txt" | "kni") {
                assert!(!expected.is_empty(), "live names must match {query:?}");
            }
            for split in [false, true] {
                generation += 1;
                let strict = split.then(|| matcher.strict());
                worker.score_slots(
                    strict.as_ref().unwrap_or(&matcher),
                    &index,
                    0,
                    &mut slots,
                    generation,
                    &mut [],
                );
                if split {
                    worker.fill_slots(&matcher, &index, 0, &mut slots, generation, &mut []);
                }
                let actual: Vec<_> = slots
                    .iter()
                    .enumerate()
                    .filter_map(|(id, slot)| {
                        let score = slot.current_score(generation)?;
                        (score > 0).then_some((score, id as u32))
                    })
                    .collect();
                assert_eq!(
                    actual, expected,
                    "{query:?}, split={split}, patched={patched}"
                );
            }
        }
    }
}

#[test]
fn name_bitmaps_reject_names_missing_more_letters_than_the_typo_budget() {
    let mut index = Index::new();
    for name in ["abcdefgh", "xbcdefgh", "xycdefgh", "xyzdefgh"] {
        assert!(index.push(name, false));
    }
    index.finish();

    let query = Matcher::new("abcdefgh");
    assert_eq!(index.names.filter(query.bits, 1).word_group(0)[0] & 0b1111, 0b0011);
    assert_eq!(index.names.filter(query.bits, 2).word_group(0)[0] & 0b1111, 0b0111);
}

#[test]
fn name_bitmaps_fill_typos_on_four_aligned_chunks() {
    let mut index = Index::new();
    let chunk = PARALLEL_SCORE_AT.div_ceil(4).next_multiple_of(GROUP_NAMES) + GROUP_NAMES;
    let count = 4 * chunk - 1;
    let witnesses = [
        (GROUP_NAMES - 1, "xycdefgh"),
        (GROUP_NAMES, "xzcdefgh"),
        (chunk - 1, "yxcdefgh"),
        (chunk, "yzcdefgh"),
        (2 * chunk, "zxcdefgh"),
        (3 * chunk, "zycdefgh"),
        (count - 1, "uvcdefgh"),
    ];
    for id in 0..count {
        if let Some((_, name)) = witnesses.iter().find(|&&(at, _)| at == id) {
            assert!(index.push(name, false));
        } else {
            assert!(index.push(format!("{id:04}"), false));
        }
    }
    index.finish();
    assert_eq!(index.names.len(), count);

    let matcher = Matcher::new("abcdefgh");
    let strict = matcher.strict();
    let rows = Rows::All(index.len());
    let mut full = QueryScratch::default();
    full.begin(&index);
    full.pinned_cores = Some(1);
    full.names(&matcher, None, rows, &index);

    let mut split = QueryScratch::default();
    split.begin(&index);
    split.pinned_cores = Some(4);
    assert_eq!(split.threads(count), 4);
    split.names(&matcher, Some(&strict), rows, &index);
    for (id, _) in witnesses {
        assert_eq!(full.name(id as u32), Some(TYPO - 2 * TYPO_EDIT));
        assert_eq!(split.name(id as u32), None);
    }

    split.fill_typos(&matcher, &index);
    for id in 0..count as u32 {
        assert_eq!(split.name(id), full.name(id), "name ID {id}");
    }
}
