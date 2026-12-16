use super::*;
use crate::backend::searchtypo;

fn chars(bytes: &[u8]) -> Vec<char> {
    String::from_utf8_lossy(bytes).chars().collect()
}

fn boundary(hay: &[char], i: usize) -> bool {
    i == 0 || separator(hay[i - 1]) || (hay[i].is_uppercase() && !hay[i - 1].is_uppercase())
}

// Exhaustive predecessor alignment is independent of the streaming maximum used in production.
fn alignment(query: &[char], hay: &[char], base: usize) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let mut age = vec![0i32; hay.len() + 1];
    let mut word_start = base;
    for (at, _) in hay.iter().enumerate() {
        if at >= base && boundary(hay, at) {
            word_start = at;
        }
        let gap = at < base || query.len() < 3 || at - word_start < 7;
        age[at + 1] = age[at] + i32::from(gap);
    }
    let mut table = vec![vec![None; hay.len()]; query.len()];
    for k in 0..query.len() {
        for at in 0..hay.len() {
            if query[k] != hay[at].to_lowercase().next().unwrap() {
                continue;
            }
            let bonus = i32::from(boundary(hay, at)) * 6 + i32::from(at >= base) * 4;
            table[k][at] = if k == 0 {
                Some(bonus + i32::from(query.len() >= 3 && at == base) * 16)
            } else {
                (0..at)
                    .filter_map(|previous| {
                        table[k - 1][previous].map(|score| {
                            score
                                + bonus
                                + if previous + 1 == at {
                                    8
                                } else {
                                    age[previous + 1] - age[at]
                                }
                        })
                    })
                    .max()
            };
        }
    }
    table.last().unwrap().iter().flatten().copied().max()
}

// Layer 1 holds alignments that dropped a query letter; those may only end where the matched word ends.
fn distance(query: &[char], hay: &[char], budget: usize) -> Option<usize> {
    let (mut best, mut plain) = (budget + 1, budget + 1);
    for start in 0..hay.len() {
        if !boundary(hay, start) {
            continue;
        }
        let tail: Vec<_> = hay[start..]
            .iter()
            .map(|c| c.to_lowercase().next().unwrap())
            .collect();
        let mut dp = vec![vec![vec![1000; tail.len() + 1]; query.len() + 1]; 2];
        dp[0][0][0] = 0;
        for i in 0..=query.len() {
            for j in 0..=tail.len() {
                for layer in 0..2 {
                    if i > 0 && query[i - 1].is_alphabetic() {
                        dp[1][i][j] = dp[1][i][j].min(dp[layer][i - 1][j] + 1);
                    }
                    if j > 0 && tail[j - 1].is_alphabetic() {
                        dp[layer][i][j] = dp[layer][i][j].min(dp[layer][i][j - 1] + 1);
                    }
                    if i > 0 && j > 0 {
                        let (a, b) = (query[i - 1], tail[j - 1]);
                        if a == b {
                            dp[layer][i][j] = dp[layer][i][j].min(dp[layer][i - 1][j - 1]);
                        } else if a.is_alphabetic() && b.is_alphabetic() {
                            dp[layer][i][j] = dp[layer][i][j].min(dp[layer][i - 1][j - 1] + 1);
                        }
                        if i > 1
                            && j > 1
                            && a == tail[j - 2]
                            && query[i - 2] == b
                            && a.is_alphabetic()
                            && b.is_alphabetic()
                        {
                            dp[layer][i][j] = dp[layer][i][j].min(dp[layer][i - 2][j - 2] + 1);
                        }
                    }
                }
            }
        }
        let word_end = |j: usize| {
            start + j == hay.len() || !hay[start + j].is_alphabetic() || boundary(hay, start + j)
        };
        for (j, (&kept, &dropped)) in dp[0][query.len()]
            .iter()
            .zip(&dp[1][query.len()])
            .enumerate()
        {
            best = best.min(kept);
            plain = plain.min(kept).min(dropped);
            if word_end(j) {
                best = best.min(dropped);
            }
        }
    }
    // A match only a mid-word dropped letter gives is a shadow: narrowing keeps it, answers hide it.
    if budget == 0 {
        None
    } else if best <= budget {
        Some(best)
    } else {
        (plain <= budget).then_some(searchtypo::SHADOW + plain)
    }
}

pub(crate) fn reference(query: &str, path: &[u8]) -> Option<i32> {
    let query = if query.split_whitespace().count() == 1 {
        query.trim()
    } else {
        query
    };
    let query_chars: Vec<_> = query
        .chars()
        .map(|c| c.to_lowercase().next().unwrap())
        .collect();
    if query_chars.is_empty() {
        return Some(0);
    }
    let hay = chars(path);
    let base = hay.iter().rposition(|&c| c == '/').map_or(0, |at| at + 1);
    let leaf = &hay[base..];
    let prefix = |at| {
        leaf.get(at..at + query_chars.len()).is_some_and(|text| {
            text.iter()
                .zip(&query_chars)
                .all(|(a, b)| a.to_lowercase().next() == Some(*b))
        })
    };
    let compact = if query.starts_with('.') {
        0
    } else {
        64 - leaf
            .len()
            .saturating_sub(16.max(query_chars.len() + 3))
            .div_ceil(4)
            .min(64) as i32
    };
    if prefix(0) {
        return Some(if leaf.len() == query_chars.len() {
            EXACT
        } else {
            PREFIX + compact
        });
    }
    if (1..leaf.len()).any(|at| boundary(leaf, at) && prefix(at)) {
        return Some(WORD + compact);
    }
    // A subsequence can use an acronym bonus or fall into the loose tier for an explicit extension.
    let matcher = Matcher::new(query);
    let leaf_match = alignment(&query_chars, leaf, 0).is_some();
    let loose = matcher.extension_query()
        && (leaf.is_empty()
            || !leaf
                .windows(matcher.span.unwrap_or(leaf.len()).min(leaf.len()))
                .any(|part| alignment(&query_chars, part, 0).is_some()));
    let matched = alignment(&query_chars, &hay, base).map(|score| {
        if loose {
            return LOOSE;
        }
        let mut letters = Vec::new();
        fold(
            &path[path.iter().rposition(|&c| c == b'/').map_or(0, |at| at + 1)..],
            &mut letters,
        );
        let score = score.max(
            matcher
                .acronym_score(letters.as_slice())
                .unwrap_or(i32::MIN),
        );
        (if query_chars.contains(&'/') {
            ALIGNED
        } else {
            NAME
        }) + score.clamp(-100_000, 100_000)
    });
    let budget = matcher.budget;
    let typo = distance(&query_chars, leaf, budget).map(|edits| TYPO - edits as i32 * 1000);
    let typo = if loose && leaf_match {
        None
    } else if matched == Some(LOOSE) {
        typo.filter(|&score| score > SHADOW_TYPO)
            .map(|score| score - 1)
    } else {
        typo
    };
    let mut score = matched.max(typo);
    if query_chars.contains(&'/') {
        score =
            score.max(distance(&query_chars, &hay, budget).map(|edits| TYPO - edits as i32 * 1000));
    }
    score
}

fn words(alphabet: &[u8], max: usize) -> Vec<Vec<u8>> {
    let mut out = vec![Vec::new()];
    let mut head = 0;
    for _ in 0..max {
        let end = out.len();
        for i in head..end {
            for &letter in alphabet {
                let mut word = out[i].clone();
                word.push(letter);
                out.push(word);
            }
        }
        head = end;
    }
    out
}

#[test]
fn search_matcher_matches_exhaustive_alignment_and_full_edit_matrix() {
    let names = words(b"ab1_", 4);
    for query in [
        "", "a", "ab", "ba", "aba", "aaaa", "abba", "a1ba", ".ab", "a_ba",
    ] {
        let matcher = Matcher::new(query);
        let mut scratch = searchtypo::Scratch::default();
        for name in &names {
            assert_eq!(
                matcher.full(name),
                reference(query, name),
                "{query:?} {name:?}"
            );
            let letters = chars(name);
            let mut folded = Vec::new();
            fold(name, &mut folded);
            let expected = distance(&matcher.needle, &letters, matcher.budget);
            assert_eq!(
                scratch.distance(&matcher.needle, &folded, matcher.budget),
                expected
            );
            assert_eq!(matcher.distance(&folded, &mut scratch), expected);
        }
    }
}

#[test]
fn search_matches_long_names_unicode_and_literal_punctuation() {
    for (query, name) in [
        ("ab", format!("{}ab", "ax".repeat(100))),
        ("caf\u{e9}", "CAF\u{c9}.txt".to_string()),
        ("i", "\u{130}stanbul".to_string()),
        (".svg", "icon.sxg".to_string()),
        ("render12", "render13".to_string()),
        ("render12", "render1".to_string()),
    ] {
        assert_eq!(
            Matcher::new(query).full(name.as_bytes()),
            reference(query, name.as_bytes()),
            "{query} {name}"
        );
    }
    assert!(Matcher::new(".svg").full(b"icon.sxg").is_none());
    assert!(Matcher::new("render12").full(b"render13").is_none());
}

#[test]
fn search_a_typed_folder_run_competes_with_name_matches_on_the_whole_path() {
    let folder = b"projects/editor/src/components/render_frame.rs".as_slice();
    let scattered = b"Music/folder_01/test_test_00074578_detail_detail_detail.json".as_slice();
    let contiguous = b"Music/folder_01/credit_notes.txt".as_slice();
    let word = b"Music/folder_01/notes_edit.txt".as_slice();
    let edit = Matcher::new("edit");
    for path in [
        folder,
        scattered,
        contiguous,
        word,
        b"projects/editor".as_slice(),
        b"editor/edit_x/tide/e_d_i_t".as_slice(),
    ] {
        assert_eq!(
            edit.full(path),
            reference("edit", path),
            "{}",
            String::from_utf8_lossy(path)
        );
    }
    let score = |path: &[u8]| edit.full(path).expect("a subsequence of the path");
    assert!(
        score(folder) > score(scattered),
        "a run at a folder's start beats letters scattered through a name"
    );
    assert!(
        score(contiguous) > score(folder),
        "a contiguous run inside the name still beats the folder run"
    );
    assert!(
        score(word) > score(contiguous) && score(b"projects/editor") > score(folder),
        "word and prefix classes stay above"
    );
    // A name that is itself a weak subsequence never ranks below a sibling whose name does not match at all.
    assert!(score(b"projects/editor/src/exdxixtx.rs") >= score(folder));
}

#[test]
fn search_edit_budgets_and_narrowing_are_conservative() {
    for (query, edits) in [
        ("abc", 0),
        ("abcd", 1),
        ("abcdefg", 1),
        ("abcdefgh", 2),
        (".abcdefgh", 0),
    ] {
        assert_eq!(Matcher::new(query).budget, edits);
    }
    assert!(Matcher::can_narrow("ab", "abc"));
    assert!(Matcher::can_narrow("abcd", "abcde"));
    for (before, now) in [
        ("abc", "abcd"),
        ("abcdefg", "abcdefgh"),
        ("abcd", "abcd/"),
        ("ab", "a"),
    ] {
        assert!(!Matcher::can_narrow(before, now));
    }
}

#[path = "searchmatch_edit_tests.rs"]
mod edit_tests;
