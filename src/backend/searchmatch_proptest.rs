use super::{fold, Matcher, State};
use crate::backend::searchtypo::Scratch;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4445_5409),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn arbitrary_query_scores_repeat(
        query in proptest::collection::vec(any::<char>(), 0..80),
        name in proptest::collection::vec(any::<char>(), 0..96),
    ) {
        let query: String = query.into_iter().collect();
        let name: String = name.into_iter().collect();
        let matcher = Matcher::new(&query);
        let path = format!("/parent/{name}");
        prop_assert_eq!(matcher.full(path.as_bytes()), matcher.full(path.as_bytes()));
        let mut folded = Vec::new();
        fold(name.as_bytes(), &mut folded);
        prop_assert_eq!(folded.len(), name.chars().count());
    }

    #[test]
    fn ascii_fast_path_agrees_with_the_folded_scorer(
        query in "[a-fA-F._-]{1,18}",
        name in "[a-fA-F._-]{0,72}",
    ) {
        let matcher = Matcher::new(&query);
        let mut letters = Vec::new();
        let mut state = State::new(matcher.needle.len());
        let mut edits = Scratch::default();
        let fast = matcher.name_bytes(name.as_bytes(), &mut letters, &mut state, &mut edits);
        fold(name.as_bytes(), &mut letters);
        let lowercase: String = letters.iter().map(|letter| letter.lower).collect();
        prop_assert_eq!(lowercase, name.to_ascii_lowercase());
        let folded = matcher.name(&letters, &mut state, &mut edits);
        prop_assert_eq!(fast, folded);
        prop_assert_eq!(
            fast,
            matcher.name_bytes(name.as_bytes(), &mut letters, &mut state, &mut edits)
        );
    }

    #[test]
    fn exact_then_prefix_then_a_gapped_subsequence(query in "[a-f]{2,12}") {
        let matcher = Matcher::new(&query).strict();
        let prefix = format!("{query}z");
        let gapped: String = query.chars().flat_map(|c| ['z', c]).collect();
        let exact = matcher.full(query.as_bytes()).expect("exact match");
        let prefix = matcher.full(prefix.as_bytes()).expect("prefix match");
        let gapped = matcher.full(gapped.as_bytes()).expect("subsequence match");
        prop_assert!(exact >= prefix && prefix >= gapped, "{exact} >= {prefix} >= {gapped}");
    }
}
