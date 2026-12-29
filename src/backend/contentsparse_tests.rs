use super::{parse, Record};

fn error(line: &str) -> String {
    parse(line.as_bytes()).err().expect(line)
}

#[test]
fn duplicate_type_uses_the_final_kind() {
    for (first, last, data, expected) in [
        (
            "begin",
            "end",
            r#"{"path":{"text":"../outside"}}"#,
            "ripgrep returned a path outside its scope",
        ),
        ("begin", "bogus", "{}", "unexpected ripgrep record type"),
        (
            "end",
            "match",
            r#"{"path":{"text":"./a.txt"},"binary_offset":0}"#,
            "invalid ripgrep line number",
        ),
    ] {
        for line in [
            format!(r#"{{"type":"{first}","data":{data},"type":"{last}"}}"#),
            format!(r#"{{"data":{data},"type":"{first}","t\u0079pe":"{last}"}}"#),
        ] {
            assert_eq!(error(&line), expected, "{line}");
        }
    }

    let line =
        br#"{"type":"begin","data":{"path":{"text":"./a"},"binary_offset":8},"t\u0079pe":"end"}"#;
    assert!(matches!(parse(line), Ok(Record::End { path, binary: true }) if path == b"a"));
    for line in [
        br#"{"type":"summary","data":{"stats":{"searches":1}},"type":"begin"}"#.as_slice(),
        br#"{"type":"summary","type":"begin","data":{"stats":{"searches":1}}}"#,
    ] {
        assert!(matches!(parse(line), Ok(Record::Begin)));
    }
    assert_eq!(
        error(r#"{"type":"begin","data":{},"t\u0079pe":null}"#),
        "missing ripgrep record type"
    );
}

#[test]
fn duplicate_type_can_replace_a_record_error() {
    for line in [
        br#"{"type":"match","data":{"stats":{"searches":1}},"type":"summary"}"#.as_slice(),
        br#"{"type":{},"data":{"stats":{"searches":1}},"t\u0079pe":"summary"}"#,
        br#"{"type":"bogus","data":{"stats":{"searches":1}},"type":"summary"}"#,
    ] {
        assert!(matches!(parse(line), Ok(Record::Summary(1))));
    }
    assert!(parse(br#"{"type":"match","data":[1,],"type":"begin"}"#).is_err());
}

#[test]
fn duplicate_data_uses_the_final_value() {
    for (earlier, later) in [
        (r#"{"stats":{"searches":1}}"#, r#"{"stats":{"searches":2}}"#),
        ("{}", r#"{"stats":{"searches":2}}"#),
        ("null", r#"{"stats":{"searches":2}}"#),
        (r#"{"stats":{"searches":1}}"#, "{}"),
    ] {
        for line in [
            format!(r#"{{"type":"summary","data":{earlier},"data":{later}}}"#),
            format!(r#"{{"data":{earlier},"type":"summary","d\u0061ta":{later}}}"#),
            format!(r#"{{"data":{earlier},"d\u0061ta":{later},"type":"summary"}}"#),
        ] {
            if later == "{}" {
                assert_eq!(error(&line), "missing ripgrep search count", "{line}");
            } else {
                assert!(
                    matches!(parse(line.as_bytes()), Ok(Record::Summary(2))),
                    "{line}"
                );
            }
        }
    }
    let line = br#"{"type":"begin","data":{"stats":{"searches":1}},"data":{"stats":{"searches":2}},"type":"summary"}"#;
    assert!(matches!(parse(line), Ok(Record::Summary(2))));
}

#[test]
fn duplicate_stats_replaces_the_entire_object() {
    for (earlier, later) in [
        (r#"{"searches":5}"#, "{}"),
        (r#"{"searches":5}"#, "null"),
        (r#"{"searches":5}"#, r#"{"searches":7}"#),
        (r#"{"searches":"wrong"}"#, r#"{"searches":7}"#),
        ("null", r#"{"searches":7}"#),
    ] {
        for line in [
            format!(r#"{{"type":"summary","data":{{"stats":{earlier},"stats":{later}}}}}"#),
            format!(r#"{{"data":{{"stats":{earlier},"st\u0061ts":{later}}},"type":"summary"}}"#),
        ] {
            if later == r#"{"searches":7}"# {
                assert!(
                    matches!(parse(line.as_bytes()), Ok(Record::Summary(7))),
                    "{line}"
                );
            } else {
                assert_eq!(error(&line), "missing ripgrep search count", "{line}");
            }
        }
    }
}

#[test]
fn summary_requires_a_search_count() {
    for line in [
        r#"{"type":"summary"}"#,
        r#"{"type":"summary","data":{}}"#,
        r#"{"type":"summary","data":{"stats":{}}}"#,
        r#"{"type":"summary","data":{"stats":{"searches":3,"search\u0065s":null}}}"#,
    ] {
        assert_eq!(error(line), "missing ripgrep search count");
    }
    for number in ["-1", "1.5", "1e2", "18446744073709551616"] {
        let line = format!(r#"{{"type":"summary","data":{{"stats":{{"searches":{number}}}}}}}"#);
        assert_eq!(error(&line), "invalid ripgrep search count");
    }
    let line = br#"{"type":"summary","data":{"stats":{"searches":null,"search\u0065s":0}}}"#;
    assert!(matches!(parse(line), Ok(Record::Summary(0))));
}

#[test]
fn match_accepts_reversed_key_order() {
    let line = br#"{"data":{"submatches":[{"match":{"text":"needle"},"start":3}],"lines":{"text":"a: needle\r\n"},"line_number":7,"path":{"text":"./a.txt"}},"t\u0079pe":"match"}"#;
    let Ok(Record::Hit(hit)) = parse(line) else {
        panic!("expected a hit");
    };
    assert_eq!(hit.path, b"a.txt");
    assert_eq!(hit.line_no, 7);
    assert_eq!(hit.text, "a: needle");
}

#[test]
fn match_requires_a_positive_line_and_first_submatch_except_for_binary() {
    for line_number in ["0", "null"] {
        let line = format!(
            r#"{{"type":"match","data":{{"path":{{"text":"./a"}},"line_number":{line_number},"lines":{{"text":"needle"}},"submatches":[{{"start":0,"match":{{"text":"needle"}}}}]}}}}"#
        );
        assert!(parse(line.as_bytes()).is_err(), "{line}");
    }
    let line = r#"{"type":"match","data":{"path":{"text":"./a"},"line_number":1,"lines":{"text":"needle"},"submatches":[]}}"#;
    assert_eq!(error(line), "missing ripgrep match");
    let line = br#"{"type":"match","data":{"path":{"text":"./a"},"line_number":1,"lines":{"text":"needle\u0000"},"submatches":[]}}"#;
    assert!(matches!(parse(line), Ok(Record::End { path, binary: true }) if path == b"a"));
}

#[test]
fn end_reads_binary_offset_and_exact_path_bytes() {
    for line in [
        br#"{"type":"end","data":{"path":{"text":"./a"},"binary_offset":null}}"#.as_slice(),
        br#"{"type":"end","data":{"path":{"text":"./a"}}}"#,
        br#"{"type":"end","data":{"path":{"text":"./a"},"binary_offset":0,"bin\u0061ry_offset":null}}"#,
    ] {
        assert!(matches!(parse(line), Ok(Record::End { binary: false, .. })));
    }
    let line = br#"{"type":"end","data":{"path":{"bytes":"Li//"},"binary_offset":0}}"#;
    assert!(matches!(parse(line), Ok(Record::End { path, binary: true }) if path == b"\xff"));
}

#[test]
fn rejects_trailing_tokens_and_truncated_records() {
    for line in [
        br#"{"type":"begin","data":{}}true"#.as_slice(),
        br#"{"type":"begin","data":{}"#,
        br#"{"type":"begin","data":{"msg":"cut"#,
    ] {
        assert!(parse(line).is_err());
    }
}
