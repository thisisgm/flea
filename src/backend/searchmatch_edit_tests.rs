use super::*;

// Multiplier and increment of the tests' linear congruential generator (Knuth's MMIX constants).
const LCG_MULTIPLIER: u64 = 6364136223846793005;
const LCG_INCREMENT: u64 = 1442695040888963407;

#[test]
fn search_bit_edits_match_the_reference_at_both_budgets_and_word_boundaries() {
    let mut seed = 2u64;
    let mut next = |alphabet: &[u8]| {
        seed = seed.wrapping_mul(LCG_MULTIPLIER).wrapping_add(1);
        alphabet[(seed >> 32) as usize % alphabet.len()] as char
    };
    let mut folded = Vec::new();
    let mut scratch = searchtypo::Scratch::default();
    for step in 0..20_000 {
        let query: String = (0..4 + step % 7).map(|_| next(b"aab1")).collect();
        let hay: String = (0..1 + step * 5 % 14).map(|_| next(b"ab1_")).collect();
        let matcher = Matcher::new(&query);
        fold(hay.as_bytes(), &mut folded);
        assert_eq!(
            matcher.full(hay.as_bytes()),
            reference(&query, hay.as_bytes()),
            "{query} {hay}"
        );
        assert_eq!(
            matcher.distance(&folded, &mut scratch),
            distance(&matcher.needle, &chars(hay.as_bytes()), matcher.budget),
            "{query} {hay}"
        );
    }
    for len in [8, 63, 64, 128] {
        let query = format!("{}bc", "a".repeat(len - 2));
        for hay in [
            query.clone(),
            format!("{}cb", "a".repeat(len - 2)),
            format!("x{}bc", "a".repeat(len - 3)),
        ] {
            let matcher = Matcher::new(&query);
            fold(hay.as_bytes(), &mut folded);
            assert_eq!(
                matcher.distance(&folded, &mut scratch),
                distance(&matcher.needle, &chars(hay.as_bytes()), matcher.budget)
            );
        }
    }
    let matcher = Matcher::new("caf\u{e9}");
    fold("caf\u{e8}".as_bytes(), &mut folded);
    assert_eq!(matcher.distance(&folded, &mut scratch), Some(1));
}

#[test]
fn search_fp1_a_typo_never_lists_a_word_two_edits_away() {
    // FP-1: "flac" is two edits from "flea"; dropping its "e" against the prefix "fla" only leaves a shadow narrowing keeps.
    for query in ["Flea", "flea"] {
        let matcher = Matcher::new(query);
        for path in [
            &b"audio-flac.flac"[..],
            b"music/song.flac",
            b"flags.toml",
            b"flame.png",
        ] {
            assert_eq!(
                matcher.full(path),
                Some(SHADOW_TYPO - TYPO_EDIT),
                "{query} {}",
                String::from_utf8_lossy(path)
            );
            assert_eq!(
                reference(query, path),
                Some(SHADOW_TYPO - TYPO_EDIT),
                "{query} {}",
                String::from_utf8_lossy(path)
            );
        }
        assert!(matcher
            .full(b"notes/flea.txt")
            .is_some_and(|score| score > TYPO));
    }
}

// The lane DP skips bytes that match no query position; every cell and the hit must equal fold then advance, from any carried state.
#[test]
fn search_lane_advance_matches_fold_advance_cell_for_cell() {
    let alphabet = b"abcdeEDA/_-. xyzQ0";
    let mut seed = 7u64;
    let mut next = |bound: usize| {
        seed = seed.wrapping_mul(LCG_MULTIPLIER).wrapping_add(1);
        (seed >> 33) as usize % bound
    };
    for _ in 0..20_000 {
        let query: String = (0..1 + next(6))
            .map(|_| alphabet[next(alphabet.len())] as char)
            .collect();
        let matcher = Matcher::new(&query);
        let len = matcher.needle.len();
        let parent: Vec<u8> = (0..next(9))
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let name: Vec<u8> = (0..next(14))
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let mut letters = Vec::new();
        let mut start = State::new(len);
        fold(&parent, &mut letters);
        start.advance(&matcher.needle, &letters, next(2) == 0);
        for basename in [false, true] {
            let mut want = start.clone();
            fold(&name, &mut letters);
            want.advance(&matcher.needle, &letters, basename);
            let mut got = start.clone();
            matcher.advance(&mut got, &name, &mut Vec::new(), basename);
            let show = |s: &State| (s.best.clone(), s.end.clone(), s.hit);
            assert_eq!(
                show(&got),
                show(&want),
                "query {query:?} parent {:?} name {:?} basename {basename}",
                String::from_utf8_lossy(&parent),
                String::from_utf8_lossy(&name)
            );
        }
    }
}

// The LCS bound in front of the typo automaton never drops a match: random names and near misses get the classic DP's distance.
#[test]
fn search_fs4_typo_bound_keeps_every_match() {
    let mut seed = 0x5146_5338_u64;
    let mut next = |limit: usize| {
        seed = seed
            .wrapping_mul(LCG_MULTIPLIER)
            .wrapping_add(LCG_INCREMENT);
        (seed >> 33) as usize % limit
    };
    let alphabet = b"abcdenrAEN_.-1 /";
    let mut scratch = searchtypo::Scratch::default();
    let (mut matched, mut checked) = (0, 0);
    for query in [
        "redn",
        "rend",
        "render",
        "redner_f",
        "renderfr",
        "render_fr",
        "abcd.rs",
        "nerd-bad",
        "a1b2c3d4e",
        "edito",
    ] {
        let matcher = Matcher::new(query);
        assert!(matcher.budget > 0, "{query:?} takes edits");
        for _ in 0..6000 {
            let mut name: Vec<u8> = query.as_bytes().to_vec();
            if next(3) == 0 {
                name = (0..1 + next(16))
                    .map(|_| alphabet[next(alphabet.len())])
                    .collect();
            } else {
                for _ in 0..1 + next(3) {
                    let at = next(name.len() + 1);
                    match next(4) {
                        0 if at < name.len() => name[at] = alphabet[next(alphabet.len())],
                        1 => name.insert(at, alphabet[next(alphabet.len())]),
                        2 if at < name.len() && name.len() > 1 => {
                            name.remove(at);
                        }
                        _ if at + 1 < name.len() => name.swap(at, at + 1),
                        _ => {}
                    }
                }
                if next(2) == 0 {
                    name.splice(0..0, b"x_".iter().copied());
                }
            }
            let mut folded = Vec::new();
            fold(&name, &mut folded);
            let expected = scratch.distance(&matcher.needle, &folded, matcher.budget);
            assert_eq!(
                matcher.distance(&folded, &mut scratch),
                expected,
                "{query:?} letters {:?}",
                String::from_utf8_lossy(&name)
            );
            assert_eq!(
                matcher
                    .typo
                    .ascii_distance(ascii::Ascii(&name), matcher.budget),
                Some(expected),
                "{query:?} bytes {:?}",
                String::from_utf8_lossy(&name)
            );
            matched += usize::from(expected.is_some());
            checked += 1;
        }
    }
    println!("FS4_TYPO_BOUND checked={checked} matched={matched}");
    assert!(
        matched > 5_000 && checked - matched > 5_000,
        "both outcomes ran: {matched} of {checked}"
    );
}
