// Head-bounded ranking must answer, head and rest alike, exactly what scoring every row and sorting every match answers.
use crate::backend::searchindex::family_oracle;
use crate::backend::searchindex::{rank_cmp, score_cached, Index, QueryScratch, Rows};
use crate::backend::searchmatch::{
    Matcher, ALIGNED, EXACT, HIT_SPAN, LOOSE, LOOSE_FALLBACK_PENALTY, MAX_EDITS, NAME, PREFIX,
    SHADOW_TYPO, TYPO, TYPO_EDIT, WORD,
};
use crate::backend::searchprior::alloc_tests::fixture_priors;
use crate::backend::searchsession::{Session, FIRST_WINDOW_DEFAULT};
use crate::backend::testdir::TestDir;
use std::collections::BTreeSet;
use std::os::unix::ffi::OsStrExt;
use std::sync::atomic::Ordering;

#[path = "searcha42_tests.rs"]
mod a42;

const CHUNK: usize = FIRST_WINDOW_DEFAULT;
const TIERS: usize = 7;
// searchprior multiplies the raw score by this before adding the prior bonus.
const SCALE: i32 = 64;

// Score tiers from best to worst, kept apart from class() so a wrong floor there shows as a DP count mismatch here.
fn tier(score: i32) -> usize {
    [
        EXACT,
        PREFIX,
        WORD,
        ALIGNED - HIT_SPAN,
        NAME - HIT_SPAN,
        SHADOW_TYPO - MAX_EDITS as i32 * TYPO_EDIT,
    ]
    .iter()
    .position(|&floor| score >= floor)
    .unwrap_or(TIERS - 1)
}

struct Reference {
    all: Vec<u32>,
    order: Vec<crate::backend::searchreq::SearchRow>,
    raw: Vec<i32>,
    bonus: Vec<i32>,
}

// Every candidate scored with the full DP and every match sorted by rank_cmp.
fn reference(session: &Session, text: &str) -> Reference {
    let index = session.index.lock().unwrap();
    let terms = crate::backend::searchtags::Tags::terms(text);
    let text = terms.text;
    let matcher = Matcher::new(&text);
    let mut raw = score_cached(
        &matcher,
        Rows::All(index.len()),
        &index,
        &mut QueryScratch::default(),
    );
    // Shadow rows never show, and typo rows only when no basename holds the query exactly, as its prefix or at a word start.
    let real = raw.iter().any(|hit| tier(hit.0) <= tier(WORD));
    let skipped = real && terms.tags.is_empty() && matcher.budget > 0;
    let fallback = |score| (TYPO - score) % TYPO_EDIT == LOOSE_FALLBACK_PENALTY;
    let all: Vec<u32> = raw
        .iter()
        .filter(|hit| !skipped || tier(hit.0) != tier(TYPO) || fallback(hit.0))
        .map(|&(_, row)| row)
        .collect();
    if matcher.budget > 0 {
        raw.retain_mut(|(score, _)| {
            if tier(*score) != tier(TYPO) {
                return true;
            }
            if real && fallback(*score) {
                *score = LOOSE;
                return true;
            }
            !real && *score > SHADOW_TYPO
        });
    }
    let mut ranked = raw.clone();
    crate::backend::searchprior::scale(
        session.priors,
        &session.scope,
        &session.folder,
        &index,
        &mut ranked,
        all.len(),
    );
    let applied = ranked
        .iter()
        .zip(&raw)
        .any(|(ranked, raw)| ranked.0 != raw.0);
    let mut pairs: Vec<_> = ranked
        .iter()
        .copied()
        .zip(raw.iter().map(|hit| hit.0))
        .collect();
    if text.contains('/') {
        family_oracle::order(&index, &mut pairs);
    } else {
        pairs.sort_by(|a, b| rank_cmp(&index, &a.0, &b.0));
    }
    Reference {
        all,
        order: pairs
            .iter()
            .map(|&(hit, _)| index.result(hit.1 as usize))
            .collect(),
        raw: pairs.iter().map(|&(_, raw)| raw).collect(),
        bonus: pairs
            .iter()
            .map(|&((ranked, _), raw)| if applied { ranked - raw * SCALE } else { 0 })
            .collect(),
    }
}

#[derive(Default)]
struct Seen {
    boundaries: BTreeSet<usize>,
    // (boundary tier, next tier the answer holds below it) when that next tier needs a DP, so merging the two over-evaluates.
    deferred: BTreeSet<(usize, usize)>,
    boundary_bonus: i32,
    typo_edge: bool,
    negative_name: bool,
    window_past_total: bool,
}

// One typed prefix: the answer's head, total and match list, then every rest chunk until the rest is spent.
fn check(
    session: &mut Session,
    r#gen: &mut usize,
    text: &str,
    window: usize,
    seen: &mut Seen,
) -> (usize, usize) {
    let want = reference(session, text);
    {
        let index = session.index.lock().unwrap();
        index.name_dp.store(0, Ordering::Relaxed);
        index.path_dp.store(0, Ordering::Relaxed);
    }
    *r#gen += 1;
    let answer = session.query(*r#gen, text, window).unwrap();
    let dp = {
        let index = session.index.lock().unwrap();
        index.name_dp.load(Ordering::Relaxed) + index.path_dp.load(Ordering::Relaxed)
    };
    let head = window.min(want.order.len());
    assert_eq!(answer.total, want.order.len(), "{text:?} total");
    assert_eq!(session.last_matches, want.all, "{text:?} all");
    assert_eq!(answer.rows, want.order[..head], "{text:?} head of {window}");
    let mut adopted = head;
    while let Some(rows) = session.take_rest_chunk(adopted + CHUNK, adopted) {
        assert!(!rows.is_empty(), "{text:?} empty chunk at {adopted}");
        assert_eq!(
            rows,
            want.order[adopted..adopted + rows.len()],
            "{text:?} rest chunk at {adopted}"
        );
        adopted += rows.len();
    }
    assert_eq!(adopted, want.order.len(), "{text:?} rest spent");
    let boundary = if head == 0 {
        TIERS
    } else {
        tier(want.raw[head - 1])
    };
    let next = want
        .raw
        .iter()
        .map(|&raw| tier(raw))
        .filter(|&below| below > boundary)
        .min();
    if let Some(next) =
        next.filter(|&next| head > 0 && (tier(ALIGNED)..=tier(NAME)).contains(&next))
    {
        seen.deferred.insert((boundary, next));
    }
    if head > 0 {
        seen.boundaries.insert(boundary);
        seen.boundary_bonus = seen.boundary_bonus.max(
            want.raw
                .iter()
                .zip(&want.bonus)
                .filter(|(raw, _)| tier(**raw) == boundary)
                .map(|(_, bonus)| *bonus)
                .max()
                .unwrap_or(0),
        );
    }
    seen.typo_edge |= want.raw.contains(&(TYPO - MAX_EDITS as i32 * TYPO_EDIT));
    seen.negative_name |= want
        .raw
        .iter()
        .any(|&raw| (NAME - HIT_SPAN..NAME).contains(&raw));
    seen.window_past_total |= window > want.order.len() && !want.order.is_empty();
    // Rows whose class needs a DP and that sit in the boundary tier or above: the most a bounded answer may evaluate.
    let pending = want
        .raw
        .iter()
        .filter(|&&raw| (tier(ALIGNED)..=tier(NAME)).contains(&tier(raw)) && tier(raw) <= boundary)
        .count();
    (dp, pending)
}

fn priors_for(
    dir: &TestDir,
    index: &Index,
    files_every: usize,
    folders_every: usize,
) -> &'static crate::backend::searchprior::Priors {
    let absolute = |row| {
        let mut path = dir.path().as_os_str().as_bytes().to_vec();
        path.push(b'/');
        path.extend_from_slice(&index.raw(row));
        path
    };
    let files = (0..index.len())
        .filter(|&row| !index.is_dir(row))
        .step_by(files_every)
        .map(absolute)
        .collect();
    let folders = (0..index.len())
        .filter(|&row| index.is_dir(row))
        .step_by(folders_every)
        .map(absolute)
        .collect();
    let priors = Box::leak(Box::new(fixture_priors(files, folders)));
    assert!(!priors.is_empty());
    priors
}

#[path = "searchrank_corpus_tests.rs"]
mod corpus;

#[path = "searchrank_bounds_tests.rs"]
mod bounds;
