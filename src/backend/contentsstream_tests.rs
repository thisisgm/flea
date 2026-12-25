use super::super::{parse, Record};
use super::*;

// Feeds rg's output in pieces of `size` bytes and gives the finished records.
fn split(text: &str, query: &str, size: usize) -> Vec<String> {
    let mut records = Records::new(query);
    let mut got = Vec::new();
    for chunk in text.as_bytes().chunks(size) {
        let within = records.feed(chunk, |line| {
            got.push(String::from_utf8(line.to_vec()).unwrap());
            Ok(())
        });
        assert!(within.unwrap());
        assert!(records.pending.len() <= WHOLE_RECORD);
    }
    assert!(records.is_empty());
    got
}

// Sample output: rg's record for one line holding `query` at byte `start`, matched twice, then a short record.
fn output(key: &str, line: &str, query: &str, start: usize) -> String {
    let query = escaped(query);
    format!(
        concat!(
            r#"{{"type":"match","data":{{"path":{{"text":"./a,[b"}},"lines":{{"{}":"{}"}},"line_number":7,"#,
            r#""absolute_offset":40,"submatches":[{{"match":{{"text":"{}"}},"start":{},"end":0}},"#,
            r#"{{"match":{{"text":"]"}},"start":2,"end":3}},{{"match":{{"text":"x"}},"start":4,"end":5}}]}}}}"#,
            "\n",
            r#"{{"type":"begin","data":{{"path":{{"text":"./b"}}}}}}"#,
            "\n"
        ),
        key, line, query, start
    )
}

fn shown(record: &str) -> String {
    let Ok(Record::Hit(hit)) = parse(record.as_bytes()) else {
        panic!("lost the match in {} bytes", record.len());
    };
    assert_eq!((hit.path.as_slice(), hit.line_no), (&b"a,[b"[..], 7));
    hit.text
}

#[test]
fn a_huge_line_split_anywhere_shows_the_text_around_its_first_match() {
    // Every "\n" and "\u001b" holds letters of the query that are not in the line.
    for (query, unit) in [
        ("n0", "é\\n0\\u001b\\\\"),
        ("\"\\", "a\\\\\\u0022b"),
        ("é", "e\\t"),
    ] {
        let before = unit.repeat(20_000);
        let after = "z".repeat(90_000);
        let line = format!("{before}{}{after}{}", escaped(query), escaped(query));
        let decoded: String = format!("{}{query}", decode(&before));
        let text = output("text", &line, query, decoded.len() - query.len());
        let mut tail = decoded.len() - query.len() - CONTEXT_BEFORE;
        while !decoded.is_char_boundary(tail) {
            tail += 1;
        }
        let want = format!("{}{after}", &decoded[tail..]);
        for size in [1, 2, 3, 7, 8192, text.len()] {
            let got = split(&text, query, size);
            assert_eq!(got.len(), 2, "{query} in pieces of {size}");
            assert!(got[0].len() < 2 * STRING_LIMIT, "kept {}", got[0].len());
            assert_eq!(
                shown(&got[0]),
                want[..LINE_LIMIT],
                "{query} in pieces of {size}"
            );
            assert!(got[1].contains("begin"));
        }
    }
}

fn decode(text: &str) -> String {
    crate::jsonstring::parse_string(format!("\"{text}\"").as_bytes(), &mut 0).unwrap()
}

#[test]
fn a_match_at_either_end_of_a_huge_line_is_found() {
    let fill = "y".repeat(200_000);
    let first = split(
        &output("text", &format!("needle{fill}"), "needle", 0),
        "needle",
        8192,
    );
    assert_eq!(
        shown(&first[0]),
        format!("needle{}", "y".repeat(LINE_LIMIT - 6))
    );
    let line = format!("{fill}needle\\r\\n");
    let last = split(&output("text", &line, "needle", 200_000), "needle", 8192);
    assert_eq!(shown(&last[0]), format!("{}needle", "y".repeat(32)));
}

#[test]
fn a_huge_line_that_is_not_utf8_keeps_its_beginning() {
    // "eHh4" is base64 for "xxx".
    let line = "eHh4".repeat(60_000);
    let near = split(&output("bytes", &line, "xx", 0), "xx", 8192);
    assert_eq!(shown(&near[0]), "x".repeat(LINE_LIMIT));
    let far = split(&output("bytes", &line, "eH", 150_000), "eH", 8192);
    assert_eq!(shown(&far[0]), "eH");
}

fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(a >> 2) as usize] as char);
        out.push(TABLE[(((a & 3) << 4) | (b >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[(((b & 15) << 2) | (c >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[test]
fn repeated_escapes_split_on_read_boundaries_stay_bounded() {
    // 66-byte JSON prefix + 7-byte "needle!" puts every 2-byte escape at an odd offset,
    // so every 8192-byte read ends on the first backslash of an escape.
    for (unit, decoded_char) in [("\\\\", '\\'), ("\\\"", '"')] {
        let tail = unit.repeat(100_000);
        let after = output("text", &format!("needle!{tail}"), "needle!", 0);
        let prefix_end = after.find("needle!").unwrap() + "needle!".len();
        assert_eq!(prefix_end % 2, 1, "expected odd offset before escape run");
        assert_eq!(after.as_bytes()[8191], b'\\');
        assert_eq!(after.as_bytes()[16383], b'\\');

        let got = split(&after, "needle!", 8192);
        assert_eq!(got.len(), 2);
        assert!(got[0].len() < 2 * STRING_LIMIT, "kept {}", got[0].len());
        let want = format!(
            "needle!{}",
            std::iter::repeat_n(decoded_char, LINE_LIMIT - 7).collect::<String>()
        );
        assert_eq!(shown(&got[0]), want);
        assert!(got[1].contains("begin"));

        let around = output(
            "text",
            &format!("x{tail}needle!{tail}"),
            "needle!",
            1 + 100_000,
        );
        let got = split(&around, "needle!", 8192);
        assert_eq!(got.len(), 2);
        assert!(got[0].len() < 2 * STRING_LIMIT, "kept {}", got[0].len());
        let want_around = format!(
            "{}needle!{}",
            std::iter::repeat_n(decoded_char, CONTEXT_BEFORE).collect::<String>(),
            std::iter::repeat_n(decoded_char, LINE_LIMIT - CONTEXT_BEFORE - 7).collect::<String>()
        );
        assert_eq!(shown(&got[0]), want_around);
        assert!(got[1].contains("begin"));
    }
}

#[test]
fn non_utf8_row_stays_within_line_limit_after_lossy_decoding() {
    let mut raw = b"needle".to_vec();
    raw.extend(std::iter::repeat_n(0xff, 5000));
    let record = output("bytes", &encode_base64(&raw), "needle", 0);
    let first = record.lines().next().unwrap();
    let text = shown(first);
    assert!(
        text.len() <= LINE_LIMIT,
        "lossy text grew to {}",
        text.len()
    );
    assert!(text.starts_with("needle"));
    assert_eq!(text.len(), 6 + ((LINE_LIMIT - 6) / 3) * 3);

    let mut late = vec![0xff; 2000];
    late.extend_from_slice(b"needle");
    let record = output("bytes", &encode_base64(&late), "needle", 2000);
    let first = record.lines().next().unwrap();
    let text = shown(first);
    assert!(
        text.len() <= LINE_LIMIT,
        "lossy text grew to {}",
        text.len()
    );
    assert!(text.contains("needle"));
}
