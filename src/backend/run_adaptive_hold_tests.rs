use super::*;

const MEDIUM_TREE_ROWS: usize = 100_000;
const LARGE_TREE_ROWS: usize = 110_000;
const RETRY_TREE_ROWS: usize = 170_000;
const BENCH_QUERY: &str = r#"{"c":"searchquery","query":"bench","gen":1,"count":100}"#;
const LATE_QUERY: &str = r#"{"c":"searchquery","query":"late-needle","gen":1,"count":100}"#;

// With one directory chain, no other worker can publish the padding before the query is held.
fn parked_walk(d: &TestDir) -> Wire {
    d.dir("docs/end");
    d.file("bench.txt", "");
    d.file("docs/bench-notes.txt", "");
    Wire::parked_fixture(d)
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
fn search_large_walk_releases_the_hold_before_the_cap() {
    let d = TestDir::new("search-large-hold");
    let mut wire = parked_walk(&d);
    pad_index(&wire, LARGE_TREE_ROWS);
    assert!(wire.ask(BENCH_QUERY).is_empty());
    republish_and_park(&mut wire, "end");

    let session = wire.st.search_session.as_ref().unwrap();
    let cap = session.hold_until.unwrap();
    assert!(session.walking());
    assert!(
        Instant::now() < cap,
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
    const DOCS_ROWS: usize = 2;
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
fn search_large_walk_retries_when_the_first_rows_do_not_match() {
    let d = TestDir::new("search-late-match-hold");
    d.dir("docs/end/last");
    d.file("docs/end/late-needle.txt", "");
    let mut wire = parked_walk(&d);
    pad_index(&wire, LARGE_TREE_ROWS);
    assert!(wire.ask(LATE_QUERY).is_empty());
    // Leave time to insert the synthetic retry batch in debug builds.
    wire.st.search_session.as_mut().unwrap().hold_until = Some(Instant::now() + WIRE_DEADLINE);
    republish_and_park(&mut wire, "end");
    assert!(take_progress(&mut wire).is_empty());

    pad_index(&wire, RETRY_TREE_ROWS);
    republish_and_park(&mut wire, "last");
    let first = take_progress(&mut wire);
    assert_eq!(kinds(&first), ["listed", "rows", "searched"]);
    assert!(first[1].contains("late-needle.txt"));
    assert!(first[2].contains(r#""walking":true"#));
    let session = wire.st.search_session.as_ref().unwrap();
    assert!(
        session.counters.rows_scored < LARGE_TREE_ROWS,
        "the retry scores only newly indexed rows"
    );
    let landed = wire.land();
    assert_eq!(kinds(&landed), ["listed", "rows", "searched"]);
    assert!(landed[2].contains(r#""walking":false"#));
}
