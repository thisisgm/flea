use super::*;

#[test]
fn the_session_lines_carry_their_generation() {
    let searched = searched_gen_line(11, 1040, 12.4, 7, false);
    assert_eq!(
        crate::json::field_str(&searched, "t").as_deref(),
        Some("searched")
    );
    assert_eq!(crate::json::field_usize(&searched, "gen"), Some(7));
    assert_eq!(crate::json::field_usize(&searched, "n"), Some(11));
    let opened = searchopened_line("/scope");
    assert_eq!(
        crate::json::field_str(&opened, "t").as_deref(),
        Some("searchopened")
    );
    let closed = searchclosed_line("/scope");
    assert_eq!(
        crate::json::field_str(&closed, "t").as_deref(),
        Some("searchclosed")
    );
}

#[test]
fn a_query_line_parses_and_renders_back() {
    let line = r#"{"c":"searchquery","query":"bench","gen":7,"count":100}"#;
    assert!(is_search_query_line(line));
    assert!(!is_search_query_line(r#"{"c":"search","query":"bench"}"#));
    let parsed = parse_search_query(line);
    assert_eq!(parsed, ("bench".to_string(), 7, Some(100)));
    let rendered = render_search_query(&parsed);
    assert_eq!(
        parse_search_query(&rendered),
        parsed,
        "a collapsed query re-parses"
    );
    assert_eq!(
        parse_search_query(r#"{"c":"searchquery","query":"b"}"#).1,
        0,
        "a missing gen never answers"
    );
}

// The request lines a drained burst left in `buffered`, in the order the loop runs them.
fn queued(buffered: &std::collections::VecDeque<crate::backend::events::Event>) -> Vec<String> {
    buffered
        .iter()
        .map(|event| match event {
            crate::backend::events::Event::Request(line) => line.clone(),
            _ => String::from("other"),
        })
        .collect()
}

#[test]
fn a_burst_of_five_queries_keeps_only_the_last() {
    let (tx, rx) = std::sync::mpsc::channel();
    for r#gen in 1..=5 {
        tx.send(crate::backend::events::Event::Request(format!(
            r#"{{"c":"searchquery","query":"bench{}","gen":{}}}"#,
            r#gen, r#gen
        )))
        .expect("the burst queues");
    }
    let mut buffered = std::collections::VecDeque::new();
    let now = collapse_query_burst(
        &rx,
        r#"{"c":"searchquery","query":"bench0","gen":0}"#.to_string(),
        &mut buffered,
    )
    .0;
    assert!(now.is_none(), "the first query is superseded");
    assert_eq!(
        queued(&buffered),
        [r#"{"c":"searchquery","query":"bench5","gen":5}"#],
        "only the last of the 5 answers"
    );
}

#[test]
fn a_collapsed_query_answers_in_its_own_place_among_its_siblings() {
    let (tx, rx) = std::sync::mpsc::channel();
    for line in [
        r#"{"c":"thumbcancel","rows":[]}"#,
        r#"{"c":"searchquery","query":"b2","gen":2}"#,
        r#"{"c":"searchclose"}"#,
    ] {
        tx.send(crate::backend::events::Event::Request(line.to_string()))
            .expect("the burst queues");
    }
    let mut buffered = std::collections::VecDeque::new();
    let now = collapse_query_burst(
        &rx,
        r#"{"c":"searchquery","query":"b1","gen":1}"#.to_string(),
        &mut buffered,
    )
    .0;
    assert!(now.is_none(), "the newer generation wins");
    assert_eq!(
        queued(&buffered),
        [
            r#"{"c":"thumbcancel","rows":[]}"#,
            r#"{"c":"searchquery","query":"b2","gen":2}"#,
            r#"{"c":"searchclose"}"#
        ],
        "the sibling sent before b2 runs before it, the close sent after runs after it"
    );
}

#[test]
fn a_newest_first_query_answers_before_the_siblings_drained_after_it() {
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(crate::backend::events::Event::Request(
        r#"{"c":"searchopen","path":"/other"}"#.to_string(),
    ))
    .expect("the open queues");
    let mut buffered = std::collections::VecDeque::new();
    let first = r#"{"c":"searchquery","query":"b5","gen":5}"#.to_string();
    let now = collapse_query_burst(&rx, first.clone(), &mut buffered).0;
    assert_eq!(
        now,
        Some(first),
        "gen 5 answers now, against the scope it was sent for"
    );
    assert_eq!(
        queued(&buffered),
        [r#"{"c":"searchopen","path":"/other"}"#],
        "the open sent after it waits"
    );
}
