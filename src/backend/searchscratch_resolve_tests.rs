use super::*;

fn rand(seed: &mut u64, below: usize) -> usize {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed % below as u64) as usize
}

// One read of an ASCII name gives the score name_bytes gives and, deferred, the basename score the DP gives.
#[test]
fn search_t10_name_own_is_name_bytes_and_the_dp() {
    use crate::backend::searchmatch::{ascii::Bits, PENDING_NAME};
    let mut seed = 0x9e37_79b9_7f4a_7c15;
    let letters_only = b"aAbBdDeEiIrRtT";
    let mixed = b"aAbBdDeEiIrRtT._- 09";
    let mut queries: Vec<String> = [
        "e",
        "ed",
        "edit",
        "red",
        "a.b",
        "_d",
        "rr",
        "eee",
        "x",
        ".",
        "e e",
        "deb",
        "Ab",
        "a/b",
        "caf\u{e9}",
    ]
    .map(String::from)
    .to_vec();
    for _ in 0..120 {
        let pool: &[u8] = if rand(&mut seed, 3) == 0 {
            mixed
        } else {
            letters_only
        };
        let len = 1 + rand(&mut seed, 5);
        queries.push(
            (0..len)
                .map(|_| pool[rand(&mut seed, pool.len())] as char)
                .collect(),
        );
    }
    let mut names: Vec<Vec<u8>> = [
        &b""[..],
        &[b'e'; 64],
        &[b'e'; 65],
        b"detail_detail.txt",
        b"RedNote",
        b"rEDitor",
        "caf\u{e9}_edit".as_bytes(),
    ]
    .map(<[u8]>::to_vec)
    .to_vec();
    for _ in 0..2500 {
        let len = rand(&mut seed, 70);
        names.push(
            (0..len)
                .map(|_| mixed[rand(&mut seed, mixed.len())])
                .collect(),
        );
    }
    let (mut letters, mut state, mut edits, mut bits) =
        (Vec::new(), State::new(0), Default::default(), Bits::new());
    let (mut owned, mut lifts) = (0, 0);
    for query in &queries {
        let exact = Matcher::new(query);
        let literal = if query.split_whitespace().count() == 1 {
            query.trim()
        } else {
            query
        };
        for matcher in [
            Matcher::deferred(query),
            Matcher::deferred(query).strict(),
            Matcher::new(query),
            exact.strict(),
        ] {
            for name in &names {
                state.resize(matcher.needle.len());
                let (score, own) =
                    matcher.name_own(name, &mut letters, &mut state, &mut edits, &mut bits);
                state.resize(matcher.needle.len());
                assert_eq!(
                    score,
                    matcher.name_bytes(name, &mut letters, &mut state, &mut edits),
                    "{query:?} {:?}",
                    String::from_utf8_lossy(name)
                );
                let Some(own) = own else { continue };
                owned += 1;
                assert_eq!(score, Some(PENDING_NAME));
                state.resize(exact.needle.len());
                assert_eq!(
                    Some(own.score()),
                    exact.name_bytes(name, &mut letters, &mut state, &mut edits),
                    "{query:?} {:?}",
                    String::from_utf8_lossy(name)
                );
                if name.len() <= 12 {
                    let needle: Vec<u8> = literal
                        .bytes()
                        .map(|byte| byte.to_ascii_lowercase())
                        .collect();
                    assert_eq!(
                        (needle.len() > 1).then_some(own.lift()),
                        brute_lift(name, &needle),
                        "{query:?} {:?}",
                        String::from_utf8_lossy(name)
                    );
                    lifts += 1;
                }
            }
        }
    }
    assert!(
        owned > 5_000 && lifts > 500,
        "deferred passes read own scores: {owned}, checked lifts: {lifts}"
    );
}

// The lift by enumeration: each chain of a later needle suffix through the name, scored as the path DP scores it after a parent column of 0.
fn brute_lift(name: &[u8], needle: &[u8]) -> Option<i32> {
    use crate::backend::searchmatch::{separator, BASENAME_BONUS, BOUNDARY_BONUS, RUN_BONUS};
    fn walk(
        name: &[u8],
        ages: &[i32],
        rest: &[u8],
        last: Option<usize>,
        score: i32,
        best: &mut Option<i32>,
    ) {
        let Some((&letter, rest)) = rest.split_first() else {
            *best = (*best).max(Some(score));
            return;
        };
        for at in last.map_or(0, |last| last + 1)..name.len() {
            if name[at].to_ascii_lowercase() != letter {
                continue;
            }
            let start = at == 0
                || separator(name[at - 1] as char)
                || (name[at].is_ascii_uppercase() && !name[at - 1].is_ascii_uppercase());
            let link = match last {
                None => -ages[at],
                Some(last) if at == last + 1 => RUN_BONUS,
                Some(last) => ages[last + 1] - ages[at],
            };
            walk(
                name,
                ages,
                rest,
                Some(at),
                score + BASENAME_BONUS + if start { BOUNDARY_BONUS } else { 0 } + link,
                best,
            );
        }
    }
    let mut best = None;
    let mut ages = vec![0; name.len() + 1];
    let mut boundary = 0;
    for (at, &byte) in name.iter().enumerate() {
        if at == 0
            || separator(name[at - 1] as char)
            || (byte.is_ascii_uppercase() && !name[at - 1].is_ascii_uppercase())
        {
            boundary = at;
        }
        ages[at + 1] = ages[at] + i32::from(needle.len() < 3 || at - boundary < 7);
    }
    for split in 1..needle.len() {
        walk(name, &ages, &needle[split..], None, 0, &mut best);
    }
    best
}

// Own scores from the name pass and the parent bound give every pending row the score the whole-path DP gives, with fewer DPs.
#[test]
fn search_t10_resolve_with_own_scores_is_the_path_dp() {
    use crate::backend::searchindex::resolve;
    use crate::backend::searchmatch::PENDING_NAME;
    use std::sync::atomic::Ordering;
    let (synthetic, _) = searchindex::fixture_tests::synthetic(TYPED_ROWS, false);
    let mut hand = Index::new();
    // Parents that hold the needle, or its head at word starts, lift a basename that holds it mid-word; others never can.
    for path in [
        "red/xrxexdx.txt",
        "re/xdx.txt",
        "r/xexdx",
        "x/xrxexdx.txt",
        "red/sub/xrxexdx.txt",
        "Red/xRxExDx",
        "edit/xexdxixt",
        "e/xe",
        "xe",
        "caf\u{e9}/xcxaxfx\u{e9}x",
        "a/b/c/d/redx.txt",
        "e/d/i/t/xeditx",
        &format!("red/{}x", "e".repeat(70)),
    ] {
        assert!(hand.push(path, false));
    }
    hand.finish();
    let queries = [
        "e",
        "ed",
        "edit",
        "red",
        "r",
        "a",
        ".",
        "x",
        "caf\u{e9}",
        "render",
        "frame",
        "rxd",
        "xe",
        "xedx",
        "edito",
        "redn",
        "d/x",
    ];
    let (mut saved, mut lifted, mut shared) = (0, false, false);
    for index in [&synthetic, &hand] {
        let few: Vec<_> = (0..index.len() as u32).step_by(7).collect();
        for rows in [Rows::All(index.len()), Rows::Subset(&few)] {
            for query in queries {
                for cores in [Some(1), Some(4)] {
                    let mut scratch = QueryScratch {
                        pinned_cores: cores,
                        ..QueryScratch::default()
                    };
                    let mut exact = score_cached(&Matcher::new(query), rows, index, &mut scratch);
                    let deferred = Matcher::deferred(query);
                    let mut hits = score_cached(&deferred, rows, index, &mut scratch);
                    let pending = hits
                        .iter()
                        .filter(|hit| {
                            hit.0 == PENDING_NAME
                                && index.rows[hit.1 as usize].parent() != searchindex::EMPTY
                        })
                        .count();
                    index.path_dp.store(0, Ordering::Relaxed);
                    resolve(&deferred, index, &mut scratch, &mut hits);
                    let path_dps = index.path_dp.swap(0, Ordering::Relaxed);
                    shared |= cores == Some(4) && scratch.counters.resolve_largest_share > 0;
                    hits.sort_unstable_by_key(|hit| hit.1);
                    exact.sort_unstable_by_key(|hit| hit.1);
                    assert_eq!(hits, exact, "{query:?} cores={cores:?} rows={}", rows.len());
                    saved += pending.saturating_sub(path_dps);
                    let score = |path: &str| {
                        exact
                            .iter()
                            .find(|hit| index.path(hit.1 as usize) == path)
                            .map(|hit| hit.0)
                    };
                    lifted |= query == "red" && score("red/xrxexdx.txt") > score("x/xrxexdx.txt");
                }
            }
        }
    }
    assert!(saved > 10_000, "own scores replaced path DPs: {saved}");
    assert!(
        lifted,
        "a parent that holds the needle lifted a basename above its own score"
    );
    assert!(shared, "the four-core scratch resolved rows across threads");
}

// An ASCII basename read as bytes holds the same needle suffix its folded letters hold.
#[test]
fn search_t10_held_suffix_reads_ascii_as_its_letters() {
    use crate::backend::searchmatch::fold;
    let mut seed = 0x2545_f491_4f6c_dd1d;
    let pool = b"aAbBdDeEnNrR._- 09";
    let (mut letters, mut folded) = (Vec::new(), Vec::new());
    let mut checked = 0;
    for query in ["redn", "n", "e.d", "rDn", "ab_", "nnn"] {
        let matcher = Matcher::new(query);
        for _ in 0..2000 {
            let len = rand(&mut seed, 20);
            let name: Vec<u8> = (0..len)
                .map(|_| pool[rand(&mut seed, pool.len())])
                .collect();
            fold(&name, &mut folded);
            let mut from = matcher.needle.len();
            for letter in folded.iter().rev() {
                if from > 0 && letter.lower == matcher.needle[from - 1] {
                    from -= 1;
                }
            }
            assert_eq!(
                crate::backend::searchindex::scoring::held_suffix(&matcher, &name, &mut letters),
                from,
                "{query:?} {:?}",
                String::from_utf8_lossy(&name)
            );
            checked += usize::from(from < matcher.needle.len());
        }
    }
    assert!(checked > 1000, "names holding a suffix: {checked}");
}

#[test]
fn search_t10_own_scores_ride_in_twelve_bytes() {
    // Every name slot and every job carries one, so it costs two i16 halves, not two i32s.
    assert_eq!(std::mem::size_of::<NameSlot>(), 12);
    assert_eq!(std::mem::size_of::<(u32, i32, Own)>(), 12);
}
