use super::*;
use crate::backend::testdir::TestDir;

// One session, ten queries typed character by character on nested directories.
fn fixture() -> TestDir {
    let d = TestDir::new("sessionten");
    d.dir("docs/work");
    d.dir("downloads");
    d.file("docs/work/bench-notes.txt", "");
    d.file("docs/bench.txt", "");
    d.file("downloads/helper.txt", "");
    d.file("bench.txt", "");
    d
}

#[test]
fn ten_queries_cost_one_walk_and_one_mountinfo_read() {
    crate::backend::mountinfo::test_reset();
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    assert_eq!(
        s.counters.walks_started, 1,
        "1 walk over the session's directories"
    );
    assert_eq!(
        s.walk_dirs(),
        4,
        "the scope, docs, docs/work and downloads over 4 directories walked"
    );
    assert_eq!(
        s.partial_reason(),
        None,
        "the fixture has complete coverage"
    );
    assert_eq!(
        crate::backend::mountinfo::test_reads(),
        1,
        "1 mountinfo read over the session's directories"
    );
    let mut previous = usize::MAX;
    for (i, len) in (1..=10).enumerate() {
        let query: String = "bench-notes".chars().take(len).collect();
        let answer = s
            .query(i + 1, &query, 100)
            .expect("each newer generation answers");
        assert_eq!(
            s.counters.walks_started,
            1,
            "still 1 walk after query {}",
            i + 1
        );
        assert_eq!(
            crate::backend::mountinfo::test_reads(),
            1,
            "still 1 mountinfo read after query {}",
            i + 1
        );
        if i > 0 {
            assert_eq!(
                s.counters.rows_scored, previous,
                "the basename prefix suppresses typos"
            );
        }
        previous = answer.total;
    }
}

#[test]
fn an_answer_materializes_only_its_first_window() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    // Three bench matches over the fixture, asked with a window of two.
    let answer = s.query(1, "bench", 2).expect("the first query answers");
    assert_eq!(answer.total, 3, "all three matches counted");
    assert_eq!(
        answer.rows.len(),
        2,
        "only the first window materializes on the key path"
    );
}

#[test]
fn a_scroll_past_the_head_extends_in_chunks_of_the_full_ranked_order() {
    let d = TestDir::new("sessionchunked");
    for i in 0..800 {
        d.file(&format!("bench-{:04}.txt", i), "");
    }
    d.file("other.txt", "");
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    // Eight hundred bench matches over the fixture, asked with a window of two.
    let answer = s.query(1, "bench", 2).expect("the first query answers");
    assert_eq!(answer.total, 800, "all eight hundred matches counted");
    let mut names: Vec<String> = answer.rows.iter().map(|row| row.0.clone()).collect();
    assert_eq!(
        s.pending_rest_len(),
        798,
        "the rest waits unranked for a scroll"
    );
    // The oracle is today's walk path over the same tree and query.
    let mut walk = crate::backend::search::Search::new(&root, "bench", false);
    let mut listing = crate::backend::listing::Listing::new();
    while !walk.step(&mut listing) {}
    walk.rank(&mut listing);
    let walk_names: Vec<String> = (0..listing.len())
        .map(|i| listing.name(i).to_string())
        .collect();
    assert_eq!(
        names,
        walk_names[..2],
        "the head is the ranked order's own prefix"
    );
    // Past the head: the request's need is two rows, so one window of 350 joins.
    let chunk = s
        .take_rest_chunk(4, names.len())
        .expect("the first chunk extends on demand");
    assert_eq!(chunk.len(), 350, "need or one window, whichever is larger");
    names.extend(chunk.iter().map(|row| row.0.clone()));
    assert_eq!(
        names,
        walk_names[..352],
        "head plus chunk one is the ranked order's own prefix"
    );
    assert_eq!(
        s.pending_rest_len(),
        448,
        "the remainder waits for the next scroll"
    );
    // Past chunk one: 352 adopted, so the chunk doubles to 352 more.
    let chunk = s
        .take_rest_chunk(452, names.len())
        .expect("the second chunk extends on demand");
    assert_eq!(chunk.len(), 352, "at least double the adopted length");
    names.extend(chunk.iter().map(|row| row.0.clone()));
    assert_eq!(
        names,
        walk_names[..704],
        "two chunks are still the ranked order's own prefix"
    );
    assert_eq!(
        s.pending_rest_len(),
        96,
        "the tail waits for the last scroll"
    );
    // To the end: the last chunk completes the whole answer in the same order.
    let chunk = s
        .take_rest_chunk(usize::MAX, names.len())
        .expect("the tail extends on demand");
    assert_eq!(chunk.len(), 96, "the held remainder");
    names.extend(chunk.iter().map(|row| row.0.clone()));
    assert_eq!(
        names, walk_names,
        "three scrolls read the whole answer in order"
    );
    assert_eq!(
        s.pending_rest_len(),
        0,
        "the last chunk spends the held rest"
    );
    assert!(
        s.take_rest_chunk(usize::MAX, names.len()).is_none(),
        "a fourth extension answers nothing"
    );
}

// 1,000 matches over ten folders: one score, a hundred path lengths, ten paths tied on each length.
fn wide_fixture() -> TestDir {
    let d = TestDir::new("sessionwide");
    for i in 0..1000 {
        d.dir(&format!("d{}", i / 100));
        d.file(
            &format!("d{}/bench{}.txt", i / 100, "a".repeat(i % 100)),
            "",
        );
    }
    d
}

#[test]
fn a_window_ranks_its_head_with_path_compares_only_at_its_edge() {
    let d = wide_fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut walk = crate::backend::search::Search::new(&root, "bench", false);
    let mut listing = crate::backend::listing::Listing::new();
    while !walk.step(&mut listing) {}
    walk.rank(&mut listing);
    let walk_names: Vec<String> = (0..listing.len())
        .map(|i| listing.name(i).to_string())
        .collect();
    let mut s = Session::open_sync(&root, &root, false);
    // A window of 45 cuts the ten paths tied on the fifth length, so five of them are ordered by name.
    for (r#gen, window) in [(1, 45), (2, 50), (3, 1000)] {
        let answer = s
            .query(r#gen, "bench", window)
            .expect("each newer generation answers");
        assert_eq!(answer.total, 1000, "1000 matches over 10 folders");
        let names: Vec<String> = answer.rows.iter().map(|row| row.0.clone()).collect();
        assert_eq!(
            names,
            walk_names[..window],
            "a window of {} is the ranked order's own prefix",
            window
        );
        // The window's own sort costs about window * log2(window) compares; one compare per match is 1000.
        let bound = 2 * window * (usize::BITS - window.leading_zeros()) as usize + 10;
        if window < 1000 {
            assert!(
                s.counters.rank_compares <= bound,
                "{} path compares for a window of {} over 1000 matches, bound {}",
                s.counters.rank_compares,
                window,
                bound
            );
        }
    }
}

#[test]
fn backspace_to_a_shorter_query_scores_the_index_with_no_walk() {
    crate::backend::mountinfo::test_reset();
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    let indexed = s.indexed();
    assert!(indexed > 0, "the walk indexed {} rows", indexed);
    let _ = s
        .query(1, "bench-notes", 100)
        .expect("the long query answers");
    s.query(2, "bench", 100).expect("the shorter query answers");
    assert_eq!(s.counters.walks_started, 1, "1 walk over both queries");
    assert_eq!(
        s.counters.rows_scored, indexed,
        "the shorter query scores the {} index rows",
        indexed
    );
}

#[test]
fn a_stale_generation_is_never_answered_after_a_newer_one() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    let _ = s.query(3, "bench", 100).expect("gen 3 answers");
    assert!(
        s.query(2, "benc", 100).is_none(),
        "gen 2 is stale after gen 3 and answers nothing"
    );
    assert!(
        s.query(3, "bench", 100).is_none(),
        "gen 3 itself answers only once"
    );
    assert!(s.query(4, "b", 100).is_some(), "gen 4 still answers");
}

#[test]
fn the_index_path_ranks_like_todays_walk_path() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    let answer = s.query(1, "bench", 100).expect("the index path answers");
    let session_names: Vec<String> = answer.rows.iter().map(|row| row.0.clone()).collect();
    let mut walk = crate::backend::search::Search::new(&root, "bench", false);
    let mut listing = crate::backend::listing::Listing::new();
    while !walk.step(&mut listing) {}
    walk.rank(&mut listing);
    let walk_names: Vec<String> = (0..listing.len())
        .map(|i| listing.name(i).to_string())
        .collect();
    assert_eq!(
        session_names,
        walk_names,
        "one tree answers in one order over {} rows",
        walk_names.len()
    );
}

#[test]
fn an_own_write_two_levels_down_shows_in_the_next_query_with_no_walk() {
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    let before = s.query(1, "bench", 100).expect("the first query answers");
    assert!(
        !before.rows.is_empty(),
        "the first query matches over {} rows",
        before.indexed
    );
    let added = d.file("docs/work/bench-new.txt", "");
    assert!(
        s.patch_after_write(&added),
        "the own write under the scope patches the index"
    );
    let after = s
        .query(2, "bench-new", 100)
        .expect("the next query answers");
    let names: Vec<String> = after.rows.iter().map(|row| row.0.clone()).collect();
    assert!(
        names.iter().any(|name| name == "docs/work/bench-new.txt"),
        "the own write shows over {} matches",
        names.len()
    );
    assert_eq!(
        s.counters.walks_started, 1,
        "still 1 walk after the own write"
    );
}

#[test]
fn an_outside_change_two_levels_down_is_visible_without_reopening() {
    crate::backend::mountinfo::test_reset();
    let d = fixture();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    d.file("docs/work/bench-deep.txt", "");
    assert!(
        s.apply_watch_deltas(),
        "the recursive event applies without another query"
    );
    let after = s.query(1, "bench-deep", 100).expect("the query answers");
    assert_eq!(after.total, 1);
    assert_eq!(
        s.counters.walks_started, 1,
        "the existing blocks were patched"
    );
    assert_eq!(
        crate::backend::mountinfo::test_reads(),
        1,
        "no scope reopen or mount-table sweep"
    );
}

#[test]
fn a_tag_term_filters_the_session_answer() {
    let d = TestDir::new("sessiontag");
    d.file("holiday.jpg", "");
    d.file("notes.txt", "");
    crate::backend::tags::write_names(&d.join("holiday.jpg"), &["Red".to_string()]).unwrap();
    let root = d.path().to_str().expect("utf-8").to_string();
    let mut s = Session::open_sync(&root, &root, false);
    // The first tag term starts the read off the loop and answers partial; held, so a fast read cannot land before the answer.
    s.tags.hold_read();
    assert!(
        s.query(1, "tag:Red", 100)
            .expect("the tag query answers")
            .walking,
        "the first ask stands on unread names"
    );
    s.tags.release_read();
    s.tags.wait_read();
    let answer = s.query(2, "tag:Red", 100).expect("the tag query answers");
    let names: Vec<String> = answer.rows.iter().map(|row| row.0.clone()).collect();
    assert_eq!(
        names,
        ["holiday.jpg"],
        "only the tagged file answers the tag term"
    );
    let combined = s
        .query(3, "tag:Red holiday", 100)
        .expect("the tag term combines with the fuzzy text");
    let names: Vec<String> = combined.rows.iter().map(|row| row.0.clone()).collect();
    assert_eq!(names, ["holiday.jpg"]);
    let missed = s
        .query(4, "tag:Red notes", 100)
        .expect("the tag term refuses what the text alone would keep");
    assert_eq!(
        missed.total, 0,
        "notes.txt carries no Red tag over {} indexed rows",
        missed.indexed
    );
    let plain = s
        .query(5, "notes", 100)
        .expect("a query with no tag term answers as today");
    let names: Vec<String> = plain.rows.iter().map(|row| row.0.clone()).collect();
    assert_eq!(names, ["notes.txt"]);
}

#[test]
fn search_empty_query_releases_candidates_and_held_results() {
    let d = fixture();
    let root = d.path().to_str().unwrap();
    let mut session = Session::open_sync(root, root, false);
    session.query(1, "bench", 1).unwrap();
    assert!(session.pending_rest_len() > 0);
    session.last_matches.reserve(8192);

    assert!(session.claim_gen(2, "", 1));
    assert_eq!(session.last_matches.capacity(), 0);
    assert!(session.pending_rest.is_none());
}

#[path = "searchsession_walk_tests.rs"]
mod walk_tests;
