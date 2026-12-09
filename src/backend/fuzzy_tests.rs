use super::*;

fn score(hay: &str, query: &str) -> Option<i32> {
    Fuzzy::new(query).score(hay)
}

#[test]
fn the_operators_own_example_matches_across_the_separator() {
    // "dwnhelp should find downloads/helper.txt", which substring matching never could.
    assert!(score("downloads/helper.txt", "dwnhelp").is_some());
    assert!(score("downloads/helper.txt", "help").is_some());
    assert!(score("downloads/helper.txt", "zzz").is_none());
}

#[test]
fn a_query_out_of_order_is_not_a_match() {
    assert!(score("helper.txt", "pleh").is_none());
    assert!(score("abc", "abcd").is_none());
}

#[test]
fn case_folds_both_ways_including_beyond_ascii() {
    assert!(score("Bench-Notes.md", "bench").is_some());
    assert!(score("BENCH", "bench").is_some());
    assert!(score("CAFÉ.txt", "café").is_some());
    assert!(score("café.txt", "CAFÉ").is_some());
}

#[test]
fn an_empty_query_matches_every_candidate() {
    assert_eq!(score("anything", ""), Some(0));
    assert_eq!(score("", ""), Some(0));
}

#[test]
fn a_contiguous_run_beats_a_scattered_one() {
    let s_run = score("report.txt", "rep").unwrap();
    let s_scattered = score("raspberry-pie.txt", "rep").unwrap();
    assert!(
        s_run > s_scattered,
        "run {} scattered {}",
        s_run,
        s_scattered
    );
}

#[test]
fn a_boundary_start_beats_one_inside_a_word() {
    let s_boundary = score("my-notes.txt", "notes").unwrap();
    let s_inside = score("bignotes.txt", "notes").unwrap();
    assert!(
        s_boundary > s_inside,
        "boundary {} inside {}",
        s_boundary,
        s_inside
    );
}

#[test]
fn a_camel_hump_counts_as_a_boundary() {
    let s_hump = score("SearchStrip.qml", "strip").unwrap();
    let s_flat = score("searchstrip.qml", "strip").unwrap();
    assert!(s_hump > s_flat, "hump {} flat {}", s_hump, s_flat);
}

#[test]
fn a_match_in_the_name_beats_one_in_a_parent_directory() {
    let s_name = score("notes/bench.txt", "bench").unwrap();
    let s_parent = score("bench/notes.txt", "bench").unwrap();
    assert!(s_name > s_parent, "name {} parent {}", s_name, s_parent);
}

#[test]
fn a_later_start_can_score_better_than_the_first_one() {
    // The first "a" is at 0, but the alignment that reads "ab" contiguously starts at 3.
    let s = score("axxab", "ab").unwrap();
    let greedy_only = score("axxb", "ab").unwrap();
    assert!(s > greedy_only, "restarted {} greedy {}", s, greedy_only);
}

#[test]
fn a_pathological_name_is_scored_from_a_bounded_number_of_starts() {
    let hay = "a".repeat(4096);
    // Bounded work, and still the right answer: every start scores the same here.
    assert!(score(&hay, "aa").is_some());
}

#[test]
fn scoring_a_walk_reuses_one_candidate_buffer() {
    let mut fuzzy = Fuzzy::new("bench");
    for candidate in ["docs/bench-notes.txt", "docs/café.txt", "docs/bench.txt"] {
        assert_eq!(
            fuzzy.score(candidate),
            Fuzzy::new("bench").score(candidate),
            "{candidate} scores as a fresh fold does, a wide one between ASCII ones included"
        );
    }
    assert_eq!(
        fuzzy.ascii.len(),
        "docs/bench.txt".len(),
        "the last ASCII score replaced the buffer, never appended"
    );
}

#[test]
fn the_rank_order_is_total_so_one_tree_answers_in_one_order() {
    assert_eq!(rank_order(9, "a.txt", 4, "b.txt"), Ordering::Less);
    assert_eq!(rank_order(4, "a.txt", 9, "b.txt"), Ordering::Greater);
    assert_eq!(rank_order(4, "a.txt", 4, "bb.txt"), Ordering::Less);
    assert_eq!(rank_order(4, "b.txt", 4, "a.txt"), Ordering::Greater);
    assert_eq!(rank_order(4, "a.txt", 4, "a.txt"), Ordering::Equal);
}

#[test]
fn the_jump_scorer_keeps_its_exact_scores() {
    let bounded = format!("{}ab", "ax".repeat(16));
    let scores = [
        ("report.txt", "rep", 34),
        ("raspberry-pie.txt", "rep", 16),
        ("my-notes.txt", "notes", 58),
        ("bignotes.txt", "notes", 52),
        ("SearchStrip.qml", "strip", 58),
        ("searchstrip.qml", "strip", 52),
        ("notes/bench.txt", "bench", 58),
        ("bench/notes.txt", "bench", 38),
        ("axxab", "ab", 16),
        ("axxb", "ab", 12),
        (bounded.as_str(), "ab", 6),
        ("downloads/helper.txt", "dwnhelp", 53),
        ("~/Documents/claude/omarchy", "o", 10),
        ("~/Documents/claude/omarchy", "src", 5),
        ("~/Projects/homelab/nix", "tax", -7),
    ];
    for (name, query, expected) in scores {
        assert_eq!(score(name, query), Some(expected), "{query} against {name}");
    }
}
