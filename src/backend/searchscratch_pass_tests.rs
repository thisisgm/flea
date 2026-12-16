use super::*;

// The typed queries whose stale path text and states once held 35.7 MB of a 1M session after scoring.
const TYPED: [&str; 6] = [
    "render_frame.rs",
    "redner_frame.rs",
    "editor/src/components/render",
    ".svg",
    "archive/2024/client/reports/quarterly",
    "editor/src/components/redner",
];

#[test]
fn search_g1_path_text_and_states_keep_only_the_last_generation() {
    let (index, _) = searchindex::fixture_tests::synthetic(TYPED_ROWS, false);
    let rows = Rows::All(index.len());
    // One core keeps every row on the session's shared caches, the ones this gate bounds.
    let mut scratch = QueryScratch {
        pinned_cores: Some(1),
        ..QueryScratch::default()
    };
    let (mut peak_text, mut peak_states) = (0, 0);
    for query in TYPED {
        for end in 1..=query.len() {
            score_cached(&Matcher::new(&query[..end]), rows, &index, &mut scratch);
            peak_text = peak_text.max(scratch.texts.len());
            peak_states = peak_states.max(scratch.states_used);
            assert!(
                scratch.texts.capacity() <= SHRINK_ABOVE * scratch.texts.len(),
                "{:?}: text {} of {}",
                &query[..end],
                scratch.texts.len(),
                scratch.texts.capacity()
            );
            assert!(
                scratch.states.len() <= SHRINK_ABOVE * scratch.states_used,
                "{:?}: states {} of {}",
                &query[..end],
                scratch.states_used,
                scratch.states.len()
            );
        }
    }
    assert!(
        peak_text > 0 && peak_states > 0,
        "the typed queries must build path text and states"
    );
    assert_eq!(
        (scratch.names.len(), scratch.dirs.len()),
        (index.names.len(), index.blocks.len())
    );
    let state_bytes: usize = scratch
        .states
        .iter()
        .map(|state| std::mem::size_of::<State>() + state.heap_bytes())
        .sum();
    println!("G1_GATE rows={TYPED_ROWS} names={} dirs={} jobs={} text={} states={state_bytes} peak_text={} peak_states={peak_states}",
        scratch.names.capacity() * std::mem::size_of::<NameSlot>(), scratch.dirs.capacity() * std::mem::size_of::<Directory>(),
        scratch.jobs.capacity() * std::mem::size_of::<(u32, i32)>(), scratch.texts.capacity() * std::mem::size_of::<Letter>(),
        peak_text * std::mem::size_of::<Letter>());
    score_cached(&Matcher::new("qqqq"), rows, &index, &mut scratch);
    assert_eq!(
        (scratch.texts.len(), scratch.states_used),
        (0, 0),
        "qqqq builds no path text and no states"
    );
    assert_eq!(
        (scratch.texts.capacity(), scratch.states.capacity()),
        (0, 0),
        "a query without path work frees the last one's"
    );
}

// Rows split across threads, each with its own one-directory cache, score exactly as the one-thread pass over the shared caches.
#[test]
fn search_fs4_split_row_pass_matches_the_one_thread_pass() {
    let (index, _) = searchindex::fixture_tests::synthetic(TYPED_ROWS, false);
    let half: Vec<_> = (0..index.len() as u32).filter(|row| row % 3 != 1).collect();
    assert!(
        half.len() >= crate::backend::searchindex::scoring::PARALLEL_ROWS_AT,
        "the subset must take the split arm too"
    );
    let mut one = QueryScratch {
        pinned_cores: Some(1),
        ..QueryScratch::default()
    };
    let mut split = QueryScratch {
        pinned_cores: Some(4),
        ..QueryScratch::default()
    };
    let queries = [
        "r",
        "e",
        ".",
        "render_frame.rs",
        "redner_frame.rs",
        "editor/src/components/render",
        "editor/src/components/redner",
        "edtor/src/comp",
        "archive/2024/client/reports/quarterly",
        "archve/2024/clent",
        ".svg",
        "caf\u{e9}",
        "qqqq",
        "editor render",
        "",
    ];
    for query in queries {
        for matcher in [Matcher::new(query), Matcher::deferred(query)] {
            for rows in [Rows::All(index.len()), Rows::Subset(&half)] {
                let expected = score_cached(&matcher, rows, &index, &mut one);
                assert_eq!(
                    score_cached(&matcher, rows, &index, &mut split),
                    expected,
                    "{query:?} defer={} rows={}",
                    matcher.defer,
                    rows.len()
                );
            }
        }
    }
    assert_eq!(
        split.row_workers.len(),
        4,
        "the four-core scratch took the split arms"
    );
}

// The strict pass keeps loose path matches when a real basename match hides typos.
#[test]
fn search_fs4_strict_pass_matches_the_full_pass_wherever_typos_could_show() {
    use crate::backend::searchindex::{class, score_shown, TYPO_CLASS};
    use crate::backend::searchmatch::{LOOSE, LOOSE_FALLBACK_PENALTY, TYPO, TYPO_EDIT, WORD};
    let (synthetic, _) = searchindex::fixture_tests::synthetic(TYPED_ROWS, false);
    let mut hand = Index::new();
    for path in [
        "abxd/leaf",
        "abcd/leaf",
        "redner/frame.rs",
        "render_frame.rs",
        "caf\u{e9}/caf\u{e8}.txt",
        "alphaBeta/abcd1.svg",
        "editor/src/components/render.rs",
        "edtor/src/comp/x.rs",
        "archive/2024/client/reports/quarterly.pdf",
        "quartrely.txt",
        "\u{4e2d}\u{6587}/redne.txt",
        "r\u{e9}dner.md",
        "renderer/frame_redner.rs",
        "archife.rs",
        "archife/archive.rs",
    ] {
        assert!(hand.push(path, false));
    }
    // Digit rows take the hand index to the whole-table arm, whose name table holds parent-only names such as abxd and redner.
    for pad in 0..searchindex::PARALLEL_SCORE_AT {
        assert!(hand.push(format!("{pad:04}"), false));
    }
    hand.finish();
    let queries = [
        "abxd",
        "redner",
        "render_frame.rs",
        "redner_frame.rs",
        "editor/src/components/render",
        "editor/src/components/redner",
        "edtor/src/comp",
        "archve/2024/clent",
        "redn",
        "redne",
        "rendr",
        "edito",
        "caf\u{e8}",
        "cafe",
        "abxd/leaf",
        "abdc/leaf",
        "quarterly",
        "quartrely",
        ".svg",
        "zzzz",
        "r\u{e9}dne",
        "frame",
        "archife.rs",
    ];
    let (mut strict, mut full_answers, mut fallbacks) = (0, 0, 0);
    for index in [&synthetic, &hand] {
        let few: Vec<_> = (0..index.len() as u32).step_by(7).collect();
        for rows in [Rows::All(index.len()), Rows::Subset(&few)] {
            for query in queries {
                for matcher in [Matcher::new(query), Matcher::deferred(query)] {
                    for cores in [Some(1), None] {
                        let full = score_cached(
                            &matcher,
                            rows,
                            index,
                            &mut QueryScratch {
                                pinned_cores: cores,
                                ..QueryScratch::default()
                            },
                        );
                        let mut shown_scratch = QueryScratch {
                            pinned_cores: cores,
                            ..QueryScratch::default()
                        };
                        let (shown, typos) = score_shown(&matcher, rows, index, &mut shown_scratch);
                        assert_eq!(
                            shown_scratch.whole,
                            rows.len() == index.len(),
                            "{query:?} whole-table arm, rows={}",
                            rows.len()
                        );
                        let real = full.iter().any(|hit| class(hit.0) <= class(WORD));
                        assert_eq!(
                            typos,
                            !real || matcher.budget == 0,
                            "{query:?} rows={}",
                            rows.len()
                        );
                        let expected: Vec<_> = if typos {
                            full
                        } else {
                            full.into_iter()
                                .filter_map(|(score, row)| {
                                    if class(score) != TYPO_CLASS {
                                        Some((score, row))
                                    } else if (TYPO - score) % TYPO_EDIT == LOOSE_FALLBACK_PENALTY {
                                        fallbacks += 1;
                                        Some((LOOSE, row))
                                    } else {
                                        None
                                    }
                                })
                                .collect()
                        };
                        assert_eq!(
                            shown,
                            expected,
                            "{query:?} defer={} rows={}",
                            matcher.defer,
                            rows.len()
                        );
                        if typos {
                            full_answers += 1
                        } else {
                            strict += 1
                        }
                    }
                }
            }
        }
    }
    println!("FS4_STRICT strict={strict} full={full_answers} fallbacks={fallbacks}");
    assert!(
        fallbacks > 0,
        "the strict oracle must convert a loose fallback"
    );
    assert!(
        strict > 20 && full_answers > 20,
        "both arms ran: strict={strict} full={full_answers}"
    );
}
