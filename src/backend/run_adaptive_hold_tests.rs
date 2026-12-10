use super::*;

const MEDIUM_TREE_ROWS: usize = 100_000;
const FIRST_EARLY_ROWS: usize = 100_001;
const DOCS_ROWS: usize = 2;
const LARGE_TREE_ROWS: usize = 110_000;
const RETRY_TREE_ROWS: usize = 170_000;
const BENCH_QUERY: &str = r#"{"c":"searchquery","query":"bench","gen":1,"count":100}"#;
const BENCH_ONE_ROW: &str = r#"{"c":"searchquery","query":"bench","gen":1,"count":1}"#;
const LATE_QUERY: &str = r#"{"c":"searchquery","query":"late-needle","gen":2,"count":100}"#;

// With one directory chain, no other worker can publish the padding before the query is held.
fn parked_walk(d: &TestDir) -> Wire {
    d.dir("docs/end");
    d.file("bench.txt", "");
    d.file("docs/bench-notes.txt", "");
    let mut probes = WalkProbes::new();
    // The tests need the publication wake to be the only source of progress.
    probes.skip_progress_ticks = true;
    Wire::parked_fixture(d, probes)
}

fn pad_index(wire: &Wire, rows: usize) {
    let session = wire.st.search_session.as_ref().unwrap();
    let mut index = session.index.lock().unwrap();
    for row in index.len()..rows {
        assert!(index.push(format!("pad-{row}"), false));
    }
}

fn republish_and_park(wire: &mut Wire, dir: &str) {
    let probes = &wire.st.search_session.as_ref().unwrap().probes;
    let (parked, release) = probes.test_hold_walk_in(dir);
    wire.release.send(()).unwrap();
    wire.release = release;
    parked.recv_timeout(WIRE_DEADLINE).unwrap();
}

fn take_progress(wire: &mut Wire) -> Vec<String> {
    let woke = wire
        .events_rx
        .try_iter()
        .any(|event| matches!(event, Event::SearchWalked));
    assert!(woke, "publishing a large index must wake the loop");
    on_search_walked(&mut wire.out, &mut wire.st, &wire.tb, &wire.pool);
    wire.taken()
}

#[test]
fn search_publish_wakes_the_hold_at_100_001_rows() {
    let d = TestDir::new("search-large-hold");
    d.dir("docs/end/last");
    let mut wire = parked_walk(&d);
    pad_index(&wire, MEDIUM_TREE_ROWS - DOCS_ROWS);
    assert!(wire.ask(BENCH_QUERY).is_empty());
    republish_and_park(&mut wire, "end");

    assert_eq!(
        wire.st.search_session.as_ref().unwrap().indexed(),
        MEDIUM_TREE_ROWS
    );
    for event in wire.events_rx.try_iter() {
        assert!(
            !matches!(event, Event::SearchWalked),
            "100,000 rows must not wake the loop"
        );
    }
    on_search_walked(&mut wire.out, &mut wire.st, &wire.tb, &wire.pool);
    assert!(wire.taken().is_empty(), "100,000 rows must stay held");
    assert!(wire.st.search_session.as_ref().unwrap().held.is_some());

    republish_and_park(&mut wire, "last");
    let session = wire.st.search_session.as_ref().unwrap();
    assert_eq!(session.indexed(), FIRST_EARLY_ROWS);
    assert!(session.walking());
    assert!(
        Instant::now() < session.hold_until.unwrap(),
        "the threshold was crossed before the cap"
    );
    let first = take_progress(&mut wire);
    assert_eq!(kinds(&first), ["listed", "rows", "searched"]);
    assert!(first[2].contains(r#""walking":true"#));

    let landed = wire.land();
    assert_eq!(kinds(&landed), ["listed", "rows", "searched"]);
    assert!(landed[2].contains(r#""walking":false"#));
}

#[test]
fn search_medium_walk_keeps_the_hold_until_landing() {
    let d = TestDir::new("search-medium-hold");
    let mut wire = parked_walk(&d);
    // The docs directory contributes a file and its child directory upon publication.
    pad_index(&wire, MEDIUM_TREE_ROWS - DOCS_ROWS);
    assert!(wire.ask(BENCH_QUERY).is_empty());
    republish_and_park(&mut wire, "end");

    on_search_walked(&mut wire.out, &mut wire.st, &wire.tb, &wire.pool);
    assert!(
        wire.taken().is_empty(),
        "progress must leave the query held"
    );
    let landed = wire.land();
    assert_eq!(kinds(&landed), ["listed", "rows", "searched"]);
    assert!(landed[2].contains(r#""walking":false"#));
}

#[test]
fn search_empty_preview_restores_the_published_answer_then_retries() {
    assert_empty_preview_restores_then_retries(false);
}

#[test]
fn search_empty_preview_rearms_with_a_poisoned_index() {
    assert_empty_preview_restores_then_retries(true);
}

fn assert_empty_preview_restores_then_retries(poison_before_rearm: bool) {
    let d = TestDir::new("search-late-match-hold");
    d.dir("docs/end/last/finish");
    d.file("docs/end/last/late-needle.txt", "");
    let mut wire = parked_walk(&d);
    pad_index(&wire, FIRST_EARLY_ROWS - DOCS_ROWS);
    assert!(wire.ask(BENCH_ONE_ROW).is_empty());
    // Keep the hold open while inserting synthetic batches in debug builds.
    wire.st.search_session.as_mut().unwrap().hold_until = Some(Instant::now() + WIRE_DEADLINE);
    republish_and_park(&mut wire, "end");
    let prior = take_progress(&mut wire);
    assert_eq!(kinds(&prior), ["listed", "rows", "searched"]);
    assert!(prior[2].contains(r#""walking":true"#));
    let remaining = if prior[1].contains("docs/bench-notes.txt") {
        "bench.txt"
    } else {
        assert!(prior[1].contains("bench.txt"));
        "docs/bench-notes.txt"
    };
    let session = wire.st.search_session.as_ref().unwrap();
    let prior_scores = session.walk_scores.clone().unwrap();
    let prior_matches = session.last_matches.clone();
    let prior_typos = session.last_typos;
    assert_eq!(session.pending_rest_len(), 1);
    assert_eq!(session.scored_len, FIRST_EARLY_ROWS);
    assert_eq!(session.matched_index_len, FIRST_EARLY_ROWS);

    // Grow the index first so an unrestored length would differ from the published length.
    pad_index(&wire, LARGE_TREE_ROWS);
    republish_and_park(&mut wire, "last");
    crate::backend::searchhold::POISON_BEFORE_HOLD_REARM.set(poison_before_rearm);
    assert!(wire.ask(LATE_QUERY).is_empty());
    let session = wire.st.search_session.as_mut().unwrap();
    assert_eq!(session.index.is_poisoned(), poison_before_rearm);
    session.index.clear_poison();
    let preview_rows = session.indexed();
    assert!(preview_rows > FIRST_EARLY_ROWS);
    assert_eq!(session.counters.rows_scored, preview_rows);
    assert_eq!(session.held.as_ref().unwrap().gen, 2);
    assert_eq!(session.last_query, "bench");
    assert_eq!(session.landing(), Some((1, "bench".to_string(), 1)));
    assert_eq!(session.last_answered_gen, 1);
    assert_eq!(session.last_matches, prior_matches);
    assert_eq!(session.last_typos, prior_typos);
    assert_eq!(session.walk_scores.as_ref(), Some(&prior_scores));
    assert_eq!(session.scored_len, FIRST_EARLY_ROWS);
    assert_eq!(session.matched_index_len, FIRST_EARLY_ROWS);
    let rest = session.take_rest_chunk(2, 1).unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].0, remaining);

    pad_index(&wire, RETRY_TREE_ROWS);
    republish_and_park(&mut wire, "finish");
    let first = take_progress(&mut wire);
    assert_eq!(kinds(&first), ["listed", "rows", "searched"]);
    assert!(first[1].contains("late-needle.txt"));
    assert!(first[2].contains(r#""walking":true"#));
    assert_eq!(crate::json::field_usize(&first[2], "gen"), Some(2));
    let session = wire.st.search_session.as_ref().unwrap();
    assert_eq!(
        session.counters.rows_scored,
        session.indexed() - preview_rows,
        "the retry scores only newly indexed rows"
    );
    let landed = wire.land();
    assert_eq!(kinds(&landed), ["listed", "rows", "searched"]);
    assert!(landed[2].contains(r#""walking":false"#));
    assert_eq!(crate::json::field_usize(&landed[2], "gen"), Some(2));
}
