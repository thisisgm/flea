use super::{icd_library, MANIFEST_BYTES};
use crate::{jsondoc, jsonmembers};
use flea::desktop_palette::colours_text;
use flea::desktop_theme::{self, Desktop};
use flea::plugin_runtime::protocol;
use proptest::prelude::*;
use proptest::test_runner::RngSeed;

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(0x4445_5409),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]

    #[test]
    fn palette_inputs_and_json_parsers_are_panic_free(
        input in proptest::collection::vec(any::<char>(), 0..192),
    ) {
        let text: String = input.into_iter().collect();
        let css = format!("@define-color window_bg_color {text}; /* {text} */");
        let ini = format!("[Colors:Window]\nBackgroundNormal={text}\n[Settings]\ngtk-application-prefer-dark-theme={text}");
        let _ = colours_text(&[&text, &css]);
        let _ = desktop_theme::resolve(None, false, &Desktop {
            kde: &ini,
            gtk4: [&css, &text, ""],
            settings: [&ini, ""],
            kde_first: true,
            ..Desktop::default()
        }, None);
        let json = format!(r#"{{"ICD":{text},"extra":null}}"#);
        for input in [&text, &json] {
            let _ = jsondoc::parse(input);
            let _ = jsonmembers::only(input, "ICD");
            let _ = icd_library(input);
        }
    }

    #[test]
    fn json_depth_and_consumer_byte_caps_hold(depth in 0usize..48, pad in 0usize..8) {
        let nested = format!("{}null{}", "[".repeat(depth), "]".repeat(depth));
        prop_assert_eq!(jsondoc::parse(&nested).is_ok(), depth < jsondoc::MAX_DEPTH);

        let icd = r#"{"ICD":{"library_path":"lib-test.so"}}"#;
        for size in [MANIFEST_BYTES - pad, MANIFEST_BYTES, MANIFEST_BYTES + 1 + pad] {
            let padded = format!("{icd}{}", " ".repeat(size - icd.len()));
            prop_assert!(jsondoc::parse(&padded).is_ok());
            let library = icd_library(&padded);
            prop_assert_eq!(library.as_deref(), (size <= MANIFEST_BYTES).then_some("lib-test.so"));
        }

        let raw = r#"{"op":"ready"}"#;
        for size in [protocol::MAX_MESSAGE - pad, protocol::MAX_MESSAGE, protocol::MAX_MESSAGE + 1 + pad] {
            let padded = format!("{raw}{}", " ".repeat(size - raw.len()));
            prop_assert_eq!(protocol::parse(padded.as_bytes()).is_ok(), size <= protocol::MAX_MESSAGE);
        }
    }

    #[test]
    fn loader_lookup_refuses_duplicates_and_nul_values(suffix in "[a-zA-Z0-9_-]{1,32}") {
        for alias in ["icd".to_owned(), format!(r"ICD\u0000{suffix}")] {
            let text = format!(r#"{{"ICD":{{"library_path":"a"}},"{alias}":{{"library_path":"b"}}}}"#);
            prop_assert!(jsondoc::parse(&text).is_ok());
            prop_assert_eq!(jsonmembers::only(&text, "ICD"), None);
            prop_assert_eq!(icd_library(&text), None);
        }
        let duplicate = format!(r#"{{"{suffix}":1,"{suffix}":2}}"#);
        let parsed = jsondoc::parse(&duplicate).expect("duplicate keys keep the last value");
        prop_assert_eq!(parsed.as_object().map(<[_]>::len), Some(1));
        prop_assert_eq!(parsed.get(&suffix).and_then(jsondoc::Json::as_f64), Some(2.0));
        prop_assert_eq!(jsonmembers::only(&duplicate, &suffix), None);

        for control in 0..=0x1f_u8 {
            let byte = char::from(control);
            let raw_key = format!("{{\"{suffix}{byte}\":0}}");
            let raw_value = format!("{{\"{suffix}\":\"{byte}\"}}");
            prop_assert!(jsondoc::parse(&raw_key).is_err());
            prop_assert!(jsondoc::parse(&raw_value).is_err());
        }
        let raw_nul = format!("{{\"{suffix}\0\":0}}");
        prop_assert_eq!(jsonmembers::only(&raw_nul, &suffix), None);
        let escaped = jsondoc::parse(r#"{"value":"\u0000"}"#).expect("escaped NUL parses");
        prop_assert_eq!(escaped.get("value").and_then(jsondoc::Json::as_str), Some("\0"));
        let nul_value = format!(r#"{{"ICD":{{"library_path":"lib\u0000{suffix}"}}}}"#);
        prop_assert_eq!(icd_library(&nul_value), None);
    }
}
