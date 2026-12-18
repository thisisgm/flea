use super::*;
use crate::backend::searchindex::fixture_tests;

const QUERIES: [&str; 5] = [
    "render_frame.rs",
    "redner_frame.rs",
    "editor/src/components/render",
    ".svg",
    "archive/2024/client/reports/quarterly",
];
const CORPUS_FILES: usize = 4000;
const SYNTHETIC_ROWS: usize = 100_000;
// Every nth file and nth folder carries a prior: sparse on the synthetic tree, dense on the corpus.
const SYNTHETIC_PRIOR_EVERY: (usize, usize) = (1500, 400);
const CORPUS_PRIOR_EVERY: (usize, usize) = (37, 11);
// searchprior's smallest direct-use bonus, 24 plus twice a strength of 1.
const DIRECT_BONUS_MIN: i32 = 26;
// Knuth's MMIX LCG; the high bits are the well-mixed ones.
const LCG_MULTIPLIER: u64 = 6364136223846793005;
const LCG_INCREMENT: u64 = 1442695040888963407;
const LCG_SHIFT: u32 = 33;
// corpus_name's arms, one per name shape.
const NAME_SHAPES: usize = 7;
// Filler between letters, so the name matches only as a spread-out subsequence.
const SPREAD_GAP: usize = 20;
const NUMBER_SUFFIXES: usize = 100;
const FOLDER_DEPTHS: usize = 4;
// One folder in this many is a one-edit typo of its word.
const TYPO_FOLDER_ONE_IN: usize = 5;
const CORPUS_SEED: u64 = 0x5eed_f53b;
// A word match no name starts with, at windows that end inside its WORD class.
const WORD_ONLY: &str = "case";
const WORD_ONLY_WINDOWS: [usize; 2] = [1, 3];
const LOOSE_FALLBACK_WINDOW: usize = 2;

fn synthetic_session(dir: &TestDir) -> Session {
    let scope = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    let (index, _) = fixture_tests::synthetic(SYNTHETIC_ROWS, false);
    session.priors = Some(priors_for(
        dir,
        &index,
        SYNTHETIC_PRIOR_EVERY.0,
        SYNTHETIC_PRIOR_EVERY.1,
    ));
    *session.index.lock().unwrap() = index;
    session
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(LCG_MULTIPLIER)
            .wrapping_add(LCG_INCREMENT);
        (self.0 >> LCG_SHIFT) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.next() % items.len()]
    }
}

const WORDS: [&str; 16] = [
    "render",
    "frame",
    "Report",
    "quarterly",
    "archive",
    "client",
    "editor",
    "components",
    "caf\u{e9}",
    "na\u{ef}ve",
    "\u{65e5}\u{672c}\u{8a9e}",
    "data2024",
    "v10",
    "snake_case",
    "CamelCase",
    "x.y",
];

fn edited(rng: &mut Rng, word: &str, edits: usize) -> String {
    let mut chars: Vec<char> = word.chars().collect();
    for _ in 0..edits {
        let at = rng.next() % chars.len();
        chars[at] = *rng.pick(&['q', 'z', 'x', '0']);
    }
    chars.into_iter().collect()
}

// Names that hold exact, prefix, word, spread-out, typo and non-ASCII matches for the corpus queries.
fn corpus_name(rng: &mut Rng) -> String {
    let word = *rng.pick(&WORDS);
    let mut name = match rng.next() % NAME_SHAPES {
        0 => word.to_string(),
        1 => format!("{}_{word}", rng.pick(&WORDS)),
        2 => edited(rng, word, 1),
        3 => edited(rng, word, 2),
        4 => word
            .chars()
            .map(|c| format!("{c}{}", "w".repeat(SPREAD_GAP)))
            .collect(),
        5 => word.to_uppercase(),
        _ => format!("{word}{}", rng.next() % NUMBER_SUFFIXES),
    };
    name.push_str(rng.pick(&["", ".rs", ".svg", ".md", ".tar.gz", "-1", " copy"]));
    name
}

fn corpus_session(dir: &TestDir) -> Session {
    let mut rng = Rng(CORPUS_SEED);
    let mut index = Index::new();
    let mut seen = BTreeSet::new();
    while seen.len() < CORPUS_FILES {
        let depth = rng.next() % FOLDER_DEPTHS;
        let mut path = String::new();
        for _ in 0..depth {
            let word = *rng.pick(&WORDS);
            let part = if rng.next().is_multiple_of(TYPO_FOLDER_ONE_IN) {
                edited(&mut rng, word, 1)
            } else {
                word.to_string()
            };
            path.push_str(&part);
            if seen.insert(path.clone()) {
                assert!(index.push(&path, true));
            }
            path.push('/');
        }
        path.push_str(&corpus_name(&mut rng));
        if seen.insert(path.clone()) {
            assert!(index.push(&path, false));
        }
    }
    // The exact basename and loose path pin the loose fallback boundary.
    for path in ["archife.rs", "archife/archive.rs"] {
        assert!(index.push(path, false));
    }
    let scope = dir.path().to_str().unwrap();
    let mut session = Session::open_sync(scope, scope, false);
    session.priors = Some(priors_for(
        dir,
        &index,
        CORPUS_PRIOR_EVERY.0,
        CORPUS_PRIOR_EVERY.1,
    ));
    *session.index.lock().unwrap() = index;
    session
}

const CORPUS_CHAINS: [&str; 20] = [
    "render_frame",
    "rendr",
    "qaurterly",
    "quartelry",
    "archive/client",
    "client/rep",
    "editor/comp",
    ".svg",
    "\u{65e5}\u{672c}",
    "caf\u{e9}",
    "data2",
    "v1",
    "x.y",
    "Report",
    "CamelCase",
    "snake",
    "frame",
    "arcrep",
    "edcomp",
    "r/f",
];
const WINDOWS: [usize; 6] = [1, 2, 7, 50, 350, 1_000_000];

// Rotate windows across typed prefixes and pin WORD and LOOSE boundary queries.
fn corpus_queries() -> Vec<(String, usize)> {
    let mut queries = Vec::new();
    for (at, chain) in CORPUS_CHAINS.iter().enumerate() {
        for (step, (offset, c)) in chain.char_indices().enumerate() {
            queries.push((
                chain[..offset + c.len_utf8()].to_string(),
                WINDOWS[(at + step) % WINDOWS.len()],
            ));
        }
    }
    queries.extend(WORD_ONLY_WINDOWS.map(|window| (WORD_ONLY.to_string(), window)));
    queries.push(("archife.rs".to_string(), LOOSE_FALLBACK_WINDOW));
    queries
}

#[test]
fn search_rb_bench_prefixes_match_full_scoring_at_100k() {
    let dir = TestDir::new("searchrbsynthetic");
    let mut session = synthetic_session(&dir);
    let (mut r#gen, mut seen) = (0, Seen::default());
    for query in QUERIES {
        for end in 1..=query.len() {
            check(&mut session, &mut r#gen, &query[..end], CHUNK, &mut seen);
        }
    }
    println!(
        "RB_SYNTHETIC boundaries={:?} boundary_bonus={}",
        seen.boundaries, seen.boundary_bonus
    );
}

#[test]
fn search_rb_seeded_corpus_matches_full_scoring_in_every_boundary_class() {
    let dir = TestDir::new("searchrbcorpus");
    let mut session = corpus_session(&dir);
    let (mut r#gen, mut seen) = (0, Seen::default());
    for (text, window) in corpus_queries() {
        check(&mut session, &mut r#gen, &text, window, &mut seen);
    }
    println!(
        "RB_CORPUS boundaries={:?} boundary_bonus={} typo_edge={} negative_name={}",
        seen.boundaries, seen.boundary_bonus, seen.typo_edge, seen.negative_name
    );
    assert_eq!(
        seen.boundaries,
        (0..TIERS).collect(),
        "every class is the boundary at least once"
    );
    assert!(
        seen.boundary_bonus >= DIRECT_BONUS_MIN,
        "a prior-boosted row sits in a boundary class"
    );
    assert!(seen.typo_edge && seen.negative_name && seen.window_past_total);
}

#[test]
fn search_rb_deferred_dp_stays_within_the_boundary_classes() {
    let dir = TestDir::new("searchrbcounts");
    let mut session = corpus_session(&dir);
    let (mut r#gen, mut seen) = (0, Seen::default());
    let (mut failures, mut evaluated) = (Vec::new(), 0);
    for (text, window) in corpus_queries() {
        let (dp, pending) = check(&mut session, &mut r#gen, &text, window, &mut seen);
        if dp > pending {
            failures.push(format!("{text:?}: {dp} DP for {pending} pending"));
        }
        evaluated += dp;
    }
    assert!(
        failures.is_empty(),
        "{} of the answers ran more DPs than their boundary classes hold: {}",
        failures.len(),
        failures.join("; ")
    );
    assert!(
        evaluated > 0,
        "the DP counters fired on at least one answer"
    );
    // ALIGNED needs a slash in the query and no name holds one, so a merged class floor can only over-evaluate at this pair.
    let pair = (tier(WORD), tier(NAME));
    assert!(
        seen.deferred.contains(&pair),
        "boundary tier {} with DP rows of tier {} waiting below it: seen {:?}",
        pair.0,
        pair.1,
        seen.deferred
    );
}

#[test]
fn search_rb_re_answers_without_any_dp_at_100k() {
    let dir = TestDir::new("searchrbre");
    let mut session = synthetic_session(&dir);
    let (mut r#gen, mut seen) = (0, Seen::default());
    check(&mut session, &mut r#gen, "r", CHUNK, &mut seen);
    let (dp, _) = check(&mut session, &mut r#gen, "re", CHUNK, &mut seen);
    assert_eq!(
        dp, 0,
        "PREFIX rows fill the window for re, so no row needs a DP"
    );
}
