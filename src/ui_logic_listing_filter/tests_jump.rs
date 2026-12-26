use super::{fuzzy_jump, next_match, position_of, prev_match};

#[test]
fn empty_query_returns_none() {
    let rows = [(0, "alpha.txt"), (1, "beta.txt")];
    assert!(fuzzy_jump("", rows).is_none());
}

#[test]
fn includes_exact_and_fuzzy_subsequences_in_listing_order_with_best_ranked() {
    let names = [
        "a_b_config.toml",
        "zebra.txt",
        "about.md",
        "lib_ab.rs",
        "other.log",
    ];
    let found = fuzzy_jump("ab", names.into_iter().enumerate()).unwrap();
    // Ascending listing order preserves all exact and fuzzy matches.
    assert_eq!(found.rows, vec![0, 2, 3]);
    // Prefix match "about.md" (row 2, index 1) outranks mid-string and fuzzy matches.
    assert_eq!(found.best, Some(1));
    assert_eq!(found.rows[found.best.unwrap()], 2);
}

#[test]
fn fuzzy_subsequence_finds_camelcase_and_separator_initials() {
    let names = ["notes.txt", "my_jump_file.rs", "readme.md", "other.txt"];
    let found = fuzzy_jump("mjf", names.into_iter().enumerate()).unwrap();
    assert_eq!(found.rows, vec![1]);
    assert_eq!(found.best, Some(0));

    let rdm = fuzzy_jump("rdm", names.into_iter().enumerate()).unwrap();
    assert_eq!(rdm.rows, vec![2]);
    assert_eq!(rdm.best, Some(0));
}

#[test]
fn typo_fallback_runs_only_when_no_exact_or_subsequence_exists() {
    let names = ["zeta.md", "notes.txt", "nuts.txt"];
    let found = fuzzy_jump("ntoes", names.into_iter().enumerate()).unwrap();
    assert_eq!(found.rows, vec![1]);
    assert_eq!(found.best, Some(0));
}

#[test]
fn wildcard_pattern_matches_glob_in_listing_order() {
    let names = ["alpha.md", "beta.rs", "gamma.rs"];
    let found = fuzzy_jump("*.rs", names.into_iter().enumerate()).unwrap();
    assert_eq!(found.rows, vec![1, 2]);
    assert_eq!(found.best, Some(0));
}

#[test]
fn next_and_prev_match_cycle_and_wrap_around_cursor() {
    let rows = [2, 5, 11];
    assert_eq!(position_of(&rows, Some(5)), Some(1));
    assert_eq!(position_of(&rows, Some(4)), None);

    assert_eq!(next_match(&rows, Some(2)), Some((5, 1)));
    assert_eq!(next_match(&rows, Some(5)), Some((11, 2)));
    assert_eq!(next_match(&rows, Some(11)), Some((2, 0)));
    assert_eq!(next_match(&rows, Some(6)), Some((11, 2)));
    assert_eq!(next_match(&rows, Some(0)), Some((2, 0)));
    assert_eq!(next_match(&rows, None), Some((2, 0)));

    assert_eq!(prev_match(&rows, Some(11)), Some((5, 1)));
    assert_eq!(prev_match(&rows, Some(5)), Some((2, 0)));
    assert_eq!(prev_match(&rows, Some(2)), Some((11, 2)));
    assert_eq!(prev_match(&rows, Some(6)), Some((5, 1)));
    assert_eq!(prev_match(&rows, Some(100)), Some((11, 2)));
    assert_eq!(prev_match(&rows, None), Some((11, 2)));

    assert_eq!(next_match(&[], Some(0)), None);
    assert_eq!(prev_match(&[], Some(0)), None);
}

#[test]
fn folded_unicode_prefers_exact_and_subsequence_over_typo_and_falls_back_when_empty() {
    let names = ["café-notes.txt", "cfae-notes.txt", "İstanbul.md", "other.log"];
    let exact = fuzzy_jump("café", names.into_iter().enumerate()).unwrap();
    assert_eq!(exact.rows, vec![0]);
    assert_eq!(exact.best, Some(0));

    let typo = fuzzy_jump("caef", names.into_iter().enumerate()).unwrap();
    assert_eq!(typo.rows, vec![0]);
    assert_eq!(typo.best, Some(0));

    let ist = fuzzy_jump("istanbul", names.into_iter().enumerate()).unwrap();
    assert_eq!(ist.rows, vec![2]);
    assert_eq!(ist.best, Some(0));
}
