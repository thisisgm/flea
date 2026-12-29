use super::{Scanner, MAX_JSON_DEPTH};
use std::borrow::Cow;

#[test]
fn reads_borrowed_strings_and_decodes_every_escape() {
    let mut s = Scanner::new(r#""plain""#);
    assert!(matches!(s.read_str(), Ok(Cow::Borrowed("plain"))));
    assert_eq!(s.at, s.bytes.len());
    let mut s = Scanner::new(r#""\"\\\/\b\f\n\r\t\u00e9\uD83D\uDE00\uD800x\uDC00""#);
    let expected = "\"\\/\u{8}\u{c}\n\r\t\u{e9}\u{1f600}\u{fffd}x\u{fffd}";
    assert!(matches!(s.read_str(), Ok(Cow::Owned(value)) if value == expected));
    assert_eq!(s.at, s.bytes.len());

    let mut s = Scanner::new(r#"{"t\u0079pe":true}"#);
    s.for_each_member(|s, key| {
        assert_eq!(key, "type");
        s.skip_value(0)
    })
    .unwrap();
    assert_eq!(s.at, s.bytes.len());
}

#[test]
fn terminal_newline_keeps_the_prefix_and_leaves_the_delimiter() {
    let input = concat!("\"\u{e9}", r#"\n",true"#);
    let mut s = Scanner::new(input);
    assert!(matches!(s.read_str(), Ok(Cow::Owned(value)) if value == "\u{e9}\n"));
    assert_eq!(s.peek(), Some(b','));

    let mut s = Scanner::new(r#""before\nafter""#);
    assert!(matches!(s.read_str(), Ok(Cow::Owned(value)) if value == "before\nafter"));
    assert_eq!(s.at, s.bytes.len());
}

#[test]
fn rejects_invalid_json_strings() {
    for byte in 0u8..=0x1f {
        for prefix in ["", r"\n"] {
            let input = format!("\"{prefix}{}\"", char::from(byte));
            assert!(Scanner::new(&input).read_str().is_err(), "{input:?}");
        }
    }
    for input in [
        r#""unterminated"#,
        r#""dangling\"#,
        r#""\q""#,
        r#""\u00xz""#,
    ] {
        assert!(Scanner::new(input).read_str().is_err(), "{input}");
    }
}

#[test]
fn reads_only_in_range_unsigned_integer_literals() {
    let maximum = usize::MAX.to_string();
    for (input, value) in [
        ("0", Some(0)),
        (maximum.as_str(), Some(usize::MAX)),
        ("-1", None),
        ("1.5", None),
        ("1e2", None),
        ("18446744073709551616", None),
    ] {
        let mut s = Scanner::new(input);
        assert_eq!(s.read_uint().unwrap(), value, "{input}");
        assert_eq!(s.at, input.len());
    }
    for number in ["01", "1.", "1e+", ".5", "+1"] {
        let input = format!(r#"{{"number":{number}}}"#);
        assert!(
            Scanner::new(&input)
                .for_each_member(|s, _| s.read_uint().map(|_| ()))
                .is_err(),
            "{input}"
        );
    }
}

#[test]
fn skip_value_bounds_nesting_and_ignores_quoted_delimiters() {
    assert_eq!(MAX_JSON_DEPTH, 64);
    for (levels, accepted) in [(MAX_JSON_DEPTH - 1, true), (MAX_JSON_DEPTH, false)] {
        let levels = usize::from(levels);
        for (start, end) in [("[", "]"), (r#"{"nest":"#, "}")] {
            let input = format!("{}null{}", start.repeat(levels), end.repeat(levels));
            let mut s = Scanner::new(&input);
            assert_eq!(s.skip_value(0).is_ok(), accepted, "{input}");
            if accepted {
                assert_eq!(s.at, input.len());
            }
        }
    }
    let input = r#"{"unknown":["{}[]:,\"\\",{"x":"}"}],"next":true}"#;
    let mut s = Scanner::new(input);
    s.skip_value(0).unwrap();
    assert_eq!(s.at, input.len());
}

#[test]
fn skip_value_rejects_missing_members_and_bad_commas() {
    for input in [
        r#"{"a":1,}"#,
        r#"{"a":1 "b":2}"#,
        r#"{"a":}"#,
        r#"{"a":1"#,
        "[1,]",
        "[1 2]",
        "[1,",
        "[,]",
    ] {
        assert!(Scanner::new(input).skip_value(0).is_err(), "{input}");
    }
}
