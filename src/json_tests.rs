use super::*;

#[test]
fn escapes_the_characters_json_forbids() {
    assert_eq!(escape("plain.txt"), "plain.txt");
    assert_eq!(escape("say \"hi\""), "say \\\"hi\\\"");
    assert_eq!(escape("back\\slash"), "back\\\\slash");
    assert_eq!(escape("two\nlines"), "two\\nlines");
    assert_eq!(escape("tab\there"), "tab\\there");
    assert_eq!(escape("cr\rhere"), "cr\\rhere");
    assert_eq!(escape("bell\u{7}"), "bell\\u0007");
    assert_eq!(escape("unit\u{1f}sep"), "unit\\u001fsep");
    assert_eq!(escape("a b"), "a b");
}

#[test]
fn leaves_unicode_alone() {
    assert_eq!(escape("caf\u{e9} \u{2615}"), "caf\u{e9} \u{2615}");
}

#[test]
fn a_value_containing_json_syntax_survives_the_scan() {
    let line = r#"{"c":"list","path":"/tmp/a\"b,\"c\":\"d","first":10}"#;
    assert_eq!(
        field_str(line, "path").as_deref(),
        Some("/tmp/a\"b,\"c\":\"d")
    );
}

#[test]
fn a_key_injected_inside_a_value_does_not_win() {
    let line = r#"{"c":"list","path":"/tmp/x\"y","first":10}"#;
    assert_eq!(field_str(line, "path").as_deref(), Some("/tmp/x\"y"));
    assert_eq!(field_usize(line, "first"), Some(10));
}

#[test]
fn a_value_containing_a_newline_survives_the_scan() {
    let line = r#"{"c":"list","path":"/tmp/two\nlines","first":1}"#;
    assert_eq!(field_str(line, "path").as_deref(), Some("/tmp/two\nlines"));
}

#[test]
fn every_json_escape_decodes_to_its_character() {
    let line = r#"{"c":"list","path":"a\"b\\c\/d\be\ff\ng\rh\tiAj","first":1}"#;
    assert_eq!(
        field_str(line, "path").as_deref(),
        Some("a\"b\\c/d\u{8}e\u{c}f\ng\rh\tiAj")
    );
}

// Issue 87, nixfred: an ASCII-safe serializer writes a folder emoji as a surrogate pair, and a
// half is not a scalar value, so the whole field used to answer None and its caller read absent.
#[test]
fn a_surrogate_pair_on_the_wire_names_its_character() {
    let line = r#"{"c":"list","path":"/x/\ud83d\udcc1 Work","first":1}"#;
    assert_eq!(
        field_str(line, "path").as_deref(),
        Some("/x/\u{1F4C1} Work")
    );
    let paths = r#"{"c":"trash","paths":["/a","/x/\ud83d\udcc1.txt"]}"#;
    assert_eq!(
        field_str_array(paths, "paths"),
        vec!["/a".to_string(), "/x/\u{1F4C1}.txt".to_string()],
        "an element that would not decode used to be dropped, and the trash answered ok for it"
    );
    let lone = r#"{"c":"list","path":"/x/\ud83d","first":1}"#;
    assert_eq!(
        field_str(lone, "path").as_deref(),
        Some("/x/\u{FFFD}"),
        "a half with no partner is the replacement character, which is what src/jsondoc.rs answers"
    );
}

#[test]
fn a_missing_or_unquoted_field_is_none_rather_than_a_panic() {
    assert_eq!(field_str(r#"{"c":"list"}"#, "path"), None);
    assert_eq!(field_str(r#"{"c":"list","path":7}"#, "path"), None);
    assert_eq!(field_usize(r#"{"c":"window"}"#, "start"), None);
    assert_eq!(field_usize(r#"{"c":"window","start":"x"}"#, "start"), None);
    assert!(!field_bool(r#"{"c":"sort"}"#, "desc"));
    assert!(!field_bool(r#"{"c":"sort","desc":truthy}"#, "desc"));
    assert!(field_bool(r#"{"c":"sort","desc":true}"#, "desc"));
}

#[test]
fn a_usize_array_keeps_the_indices_it_can_read_and_drops_the_rest() {
    assert_eq!(
        field_usize_array(r#"{"rows":[2,17,140]}"#, "rows"),
        vec![2, 17, 140]
    );
    // Order and repeats are the client's business, so both survive the scan unchanged.
    assert_eq!(
        field_usize_array(r#"{"rows":[9,0,9,0]}"#, "rows"),
        vec![9, 0, 9, 0]
    );
    assert_eq!(
        field_usize_array(r#"{"rows":[ 3 , 4 ]}"#, "rows"),
        vec![3, 4]
    );
}

#[test]
fn a_malformed_usize_array_is_empty_rather_than_a_panic() {
    // A missing key, a key that is not an array, and an empty one.
    assert!(field_usize_array(r#"{"c":"thumb"}"#, "rows").is_empty());
    assert!(field_usize_array(r#"{"rows":7}"#, "rows").is_empty());
    assert!(field_usize_array(r#"{"rows":[]}"#, "rows").is_empty());
    // A truncated line yields what it could read, which is safe because every index is clamped to the listing.
    assert_eq!(field_usize_array(r#"{"rows":[1,2"#, "rows"), vec![1, 2]);
    // A negative index, a float and a name are each dropped while their neighbours survive.
    assert_eq!(field_usize_array(r#"{"rows":[-1,5]}"#, "rows"), vec![5]);
    assert_eq!(field_usize_array(r#"{"rows":[1.5,6]}"#, "rows"), vec![6]);
    assert_eq!(field_usize_array(r#"{"rows":[nope,7]}"#, "rows"), vec![7]);
    // Wider than u64, so the parse fails and the row beside it still lands.
    assert_eq!(
        field_usize_array(r#"{"rows":[99999999999999999999999999,8]}"#, "rows"),
        vec![8]
    );
    assert_eq!(
        field_usize_array(r#"{"rows":[18446744073709551615]}"#, "rows"),
        vec![usize::MAX]
    );
}
#[test]
fn a_path_array_survives_a_comma_and_a_bracket_inside_a_path() {
    let line = r#"{"c":"trash","paths":["/home/gm/a.txt","/home/gm/b, [odd].txt"]}"#;
    assert_eq!(
        field_str_array(line, "paths"),
        vec![
            "/home/gm/a.txt".to_string(),
            "/home/gm/b, [odd].txt".to_string()
        ],
        "splitting on the comma or the bracket would tear this second path in half"
    );
}

#[test]
fn a_path_array_decodes_the_escapes_field_str_already_handles() {
    let line = r#"{"paths":["/tmp/say \"hi\".txt","/tmp/two\nlines","/tmp/caf\u00e9"]}"#;
    assert_eq!(
        field_str_array(line, "paths"),
        vec![
            "/tmp/say \"hi\".txt".to_string(),
            "/tmp/two\nlines".to_string(),
            "/tmp/caf\u{e9}".to_string()
        ]
    );
}

#[test]
fn a_missing_empty_or_malformed_path_array_is_an_empty_vector_and_never_a_panic() {
    assert!(field_str_array(r#"{"c":"trash"}"#, "paths").is_empty());
    assert!(field_str_array(r#"{"paths":[]}"#, "paths").is_empty());
    assert!(field_str_array(r#"{"paths":"not an array"}"#, "paths").is_empty());
    assert!(field_str_array(r#"{"paths":[123,456]}"#, "paths").is_empty());
    // An element with no closing quote ends the array rather than running off the line.
    assert_eq!(
        field_str_array(r#"{"paths":["/a","/unterminated"#, "paths"),
        vec!["/a".to_string()]
    );
    assert!(field_str_array("", "paths").is_empty());
}

// The character-by-character writer this file had, kept as the definition the run copier answers to.
fn escape_each(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '"' => "\\\"".into(),
            '\\' => "\\\\".into(),
            '\n' => "\\n".into(),
            '\r' => "\\r".into(),
            '\t' => "\\t".into(),
            c if (c as u32) < 0x20 => format!("\\u{:04x}", c as u32),
            c => c.to_string(),
        })
        .collect()
}

#[test]
fn copying_clean_runs_writes_the_same_bytes() {
    let mut texts: Vec<String> = (0..=0x100u32)
        .filter_map(char::from_u32)
        .map(|c| format!("a{c}{c}b"))
        .collect();
    texts.extend(["", "\"", "caf\u{e9}", "\u{65e5}\n\u{672c}", "\u{1f600}\\"].map(String::from));
    for text in texts {
        let mut line = String::from("x");
        write_escaped(&mut line, &text);
        assert_eq!(line[1..], escape_each(&text), "{text:?}");
        assert_eq!(escape(&text), escape_each(&text));
    }
}

#[test]
fn a_field_is_found_only_by_its_whole_name_outside_a_string() {
    let line = r#"{"path":"say \"first\":9","firstly":1,"first":7}"#;
    assert_eq!(field_usize(line, "first"), Some(7));
    assert_eq!(field_usize(line, "firs"), None);
    assert_eq!(field_usize(r#"{"first"}"#, "first"), None);
    assert_eq!(field_usize(r#"{"first"#, "first"), None);
}

#[test]
fn a_path_array_stops_at_its_own_bracket_and_ignores_what_follows() {
    let line = r#"{"paths":["/a"],"dest":"/should not be read as a path"}"#;
    assert_eq!(field_str_array(line, "paths"), vec!["/a".to_string()]);
}
