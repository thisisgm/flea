use super::*;
use crate::ui_logic_custom_actions::plugins::{self, Item};
use crate::ui_logic_plugin_settings::{contributions, manifest};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

fn menu_manifest(when: &str) -> String {
    format!(
        r#"{{"schemaVersion":1,"id":"example.test","name":"Test","version":"1","author":"Flea",
        "description":"Test plugin","kinds":["menu-action"],"entryPoints":{{"run":"run"}},
        "menuActions":[{{"id":"run","label":"Run","when":{when}}}]}}"#,
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4445_5409),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn jsonl_accepts_one_complete_object_through_64_kib(pad in 0usize..8, ascii in b'a'..=b'z') {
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
    fn place_uris_refuse_traversal_and_nuls(leaf in "[a-zA-Z0-9._-]{1,48}", size in 4094usize..4099) {
        let uri = format!("plugin://example.test/photos/x{leaf}");
        let path = format!("/photos/x{leaf}");
        prop_assert_eq!(place_path(&uri), Some(("example.test", path.as_str())));
        for illegal in [".", "..", "\0", "n\0ame", "\n"] {
            let bad = format!("plugin://example.test/photos/{illegal}/x{leaf}");
            prop_assert_eq!(place_path(&bad), None);
        }
        let uri = format!("plugin://example.test/{}", "x".repeat(size));
        prop_assert_eq!(place_path(&uri).is_some(), size <= MAX_PLACE_PATH_BYTES);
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

    #[test]
    fn alternating_mime_wildcards_do_linear_work(repeats in 16usize..161, extra in 0usize..65) {
        let pattern = format!("image/{}b", "a*".repeat(repeats));
        let value = format!("image/{}c", "a".repeat(repeats + extra));
        let (matched, steps) = plugins::counted_mime_match(&pattern, &value);
        prop_assert!(!matched);
        prop_assert!(steps <= pattern.len() + value.len(), "{steps} matching steps");
    }

    #[test]
    fn alternating_mime_wildcards_with_a_literal_tail_do_linear_work(repeats in 16usize..161) {
        let pattern = format!("image/{}{}b", "a*".repeat(repeats), "a".repeat(repeats));
        for (end, expected) in [('c', false), ('b', true)] {
            let value = format!("image/{}{end}", "a".repeat(3 * repeats));
            let (matched, steps) = plugins::counted_mime_match(&pattern, &value);
            prop_assert_eq!(matched, expected);
            let bound = 4 * (pattern.len() + value.len());
            prop_assert!(steps <= bound, "{steps} matching steps exceed {bound}");
        }
    }
}

#[test]
fn plugin_protocol_matches_the_published_contract() {
    let contract = jsondoc::parse(CONTRACT).expect("published contract parses");
    for (key, expected) in [
        ("protocolVersion", VERSION),
        ("maxMessageBytes", MAX_MESSAGE as u64),
        ("maxRows", MAX_ROWS as u64),
        ("maxSelection", MAX_SELECTION as u64),
        ("maxProgress", MAX_PROGRESS as u64),
        ("maxProgressBytes", MAX_PROGRESS_BYTES as u64),
    ] {
        assert_eq!(
            contract.get(key),
            Some(&Json::Num(expected.to_string())),
            "{key}"
        );
    }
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
