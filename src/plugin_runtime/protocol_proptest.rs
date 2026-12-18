use super::*;
use crate::ui_logic_custom_actions::plugins::{self, Item};
use crate::ui_logic_plugin_settings::{contributions, manifest};
use proptest::prelude::*;

fn menu_manifest(when: &str) -> String {
    format!(
        r#"{{"schemaVersion":1,"id":"example.test","name":"Test","version":"1","author":"Flea",
        "description":"Test plugin","kinds":["menu-action"],"entryPoints":{{"run":"run"}},
        "menuActions":[{{"id":"run","label":"Run","when":{when}}}]}}"#,
    )
}

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn parse_checks_the_byte_cap_for_each_split_line(pad in 0usize..8, ascii in b'a'..=b'z') {
        for size in [MAX_MESSAGE - pad, MAX_MESSAGE, MAX_MESSAGE + 1 + pad] {
            let mut frame = br#"{"op":"ready","padding":""#.to_vec();
            frame.resize(size - 2, ascii);
            frame.extend_from_slice(b"\"}\n{\"op\":\"done\"}\n");
            let mut lines = frame.split(|&b| b == b'\n');
            let first = lines.next().expect("first frame");
            prop_assert_eq!(first.len(), size);
            let result = parse(first);
            prop_assert_eq!(result.is_ok(), size <= MAX_MESSAGE);
            if let Ok(message) = result {
                prop_assert_eq!(text(&message, "op").ok(), Some("ready"));
            }
            let second = parse(lines.next().expect("next frame")).expect("next frame parses");
            prop_assert_eq!(text(&second, "op").ok(), Some("done"));
        }
        let _ = parse(&[ascii, 0, 0xff]);
    }

    #[test]
    fn place_uris_refuse_traversal_and_nuls(
        leaf in "[a-zA-Z0-9._-]{1,48}",
        tail_len in MAX_PLACE_PATH_BYTES - 2..=MAX_PLACE_PATH_BYTES + 2,
    ) {
        let uri = format!("plugin://example.test/photos/x{leaf}");
        let path = format!("/photos/x{leaf}");
        prop_assert_eq!(place_path(&uri), Some(("example.test", path.as_str())));
        for illegal in [".", "..", "\0", "n\0ame", "\n"] {
            let bad = format!("plugin://example.test/photos/{illegal}/x{leaf}");
            prop_assert_eq!(place_path(&bad), None);
        }
        // The cap counts the tail after plugin://id/. The returned path includes the slash.
        let tail = "x".repeat(tail_len);
        let uri = format!("plugin://example.test/{tail}");
        let path = format!("/{tail}");
        let expected = (tail_len <= MAX_PLACE_PATH_BYTES).then_some(("example.test", path.as_str()));
        prop_assert_eq!(place_path(&uri), expected);
    }

    #[test]
    fn manifest_and_when_are_safe_on_arbitrary_text(
        raw in proptest::collection::vec(any::<char>(), 0..96),
        mime in "image/[a-z]{1,16}",
        leaf in "[a-z]{1,24}",
    ) {
        let raw: String = raw.into_iter().collect();
        let _ = manifest::parse(&raw, false);
        let _ = manifest::parse(&menu_manifest(&raw), false);
        let _ = plugins::mime_match(&raw, &mime);
        let _ = place_path(&raw);

        let when = r#"{"under":["/shared"],"mime":["image/*"],"minItems":1}"#;
        let manifest = manifest::parse(&menu_manifest(when), false).expect("valid when");
        let actions = contributions::menu_actions(&manifest).expect("menu actions");
        for (path, eligible) in [
            (format!("/shared/{leaf}"), true),
            (format!("/shared-sibling/{leaf}"), false),
            (format!("/shared/../{leaf}"), false),
            (format!("/shared/{leaf}\0"), false),
        ] {
            let items = [Item { path, mime: mime.clone(), folder: false }];
            prop_assert_eq!(!plugins::eligible(&actions, false, &items, "/shared").is_empty(), eligible);
        }
        let invalid = manifest::parse(&menu_manifest(r#"{"under":["/shared\u0000bad"]}"#), false)
            .expect_err("when.under refuses embedded NUL");
        prop_assert_eq!((invalid.code, invalid.detail.as_str()), ("block", "when.under"));
    }

    #[test]
    fn manifest_has_a_64_kib_byte_cap(pad in 0usize..8) {
        let template = menu_manifest("{}");
        for size in [manifest::MAX_BYTES - pad, manifest::MAX_BYTES, manifest::MAX_BYTES + 1 + pad] {
            let input = format!("{template}{}", " ".repeat(size - template.len()));
            prop_assert_eq!(manifest::parse(&input, false).is_ok(), size <= manifest::MAX_BYTES);
        }
    }
}

#[test]
fn plugin_protocol_matches_the_published_contract() {
    let contract = jsondoc::parse(CONTRACT).expect("published contract parses");
    for (key, expected) in [
        ("protocolVersion", VERSION),
        ("maxMessageBytes", MAX_MESSAGE as u64),
        ("maxListMessageBytes", MAX_LIST_MESSAGE as u64),
        ("maxListNodes", MAX_LIST_NODES as u64),
        ("maxDiscoveryRows", MAX_DISCOVERY_ROWS as u64),
        ("transferTimeoutSeconds", TRANSFER_TIMEOUT_SECONDS),
        ("maxRows", MAX_ROWS as u64),
        ("maxSelection", MAX_SELECTION as u64),
        ("maxProgress", MAX_PROGRESS as u64),
        ("maxProgressBytes", MAX_PROGRESS_BYTES as u64),
        (
            "maxFileIcons",
            crate::ui_logic_plugin_settings::file_icons::MAX_ENTRIES as u64,
        ),
    ] {
        assert_eq!(
            contract.get(key),
            Some(&Json::Num(expected.to_string())),
            "{key}"
        );
    }
    let transfers = contract
        .get("transferOperations")
        .and_then(Json::as_array)
        .unwrap();
    assert_eq!(
        transfers
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<_>>(),
        TRANSFER_OPERATIONS
    );
    let operations = contract
        .get("operations")
        .and_then(Json::as_array)
        .expect("published operations");
    assert_eq!(operations.len(), OPERATIONS.len());
    for (operation, (op, kind, response)) in operations.iter().zip(OPERATIONS) {
        for (key, expected) in [("op", op), ("kind", kind), ("response", response)] {
            assert_eq!(operation.get(key).and_then(Json::as_str), Some(expected));
        }
    }
}

#[test]
fn discovery_rows_keep_their_original_limit() {
    for (op, key, field) in [
        ("targets", "targets", "state"),
        ("section", "rows", "opens"),
    ] {
        let rows = (0..=256)
            .map(|i| format!(r#"{{"id":"{i}","label":"row","{field}":"ok"}}"#))
            .collect::<Vec<_>>();
        for count in [256, 257] {
            let rows = rows[..count].join(",");
            let line = format!(r#"{{"op":"{op}","{key}":[{rows}]}}"#);
            let value = parse(line.as_bytes()).unwrap();
            assert_eq!(response(&value, op).is_ok(), count == 256);
        }
    }
}

#[test]
fn progress_counts_are_exact_whole_numbers() {
    let check = |done: &str, total: &str| {
        let line = format!(r#"{{"op":"progress","done":{done},"total":{total}}}"#);
        response(&parse(line.as_bytes()).unwrap(), "done")
    };
    for (done, total) in [
        ("1.0000000000000001", "1"),
        ("1", "1.0000000000000001"),
        ("1e-1", "1"),
        ("-0", "1"),
        ("-1", "1"),
        ("1e-9999999999", "1"),
        ("1e-400", "1"),
        ("0e999999", "1"),
        ("0", "1e100"),
        ("0", "18446744073709551616"),
        ("0", r#""1""#),
        ("0", "9000000000000000.1"),
        ("0", "9000000000000001"),
        ("1.5e1", "14.0"),
    ] {
        assert_eq!(check(done, total).unwrap_err(), "invalid plugin progress");
    }
    for (done, total) in [
        ("0", "0.0"),
        ("1.0", "1.00"),
        ("1e2", "100"),
        ("1.5e1", "15"),
        ("1500E-2", "15"),
        ("0.015E+3", "15"),
        ("9e15", "9000000000000000"),
        ("1000000000000000000000000e-24", "1"),
    ] {
        assert_eq!(check(done, total), Ok(false), "{done} of {total}");
        assert_eq!(check(total, done), Ok(false), "{total} of {done}");
    }
}
