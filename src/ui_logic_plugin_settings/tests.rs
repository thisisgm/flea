use super::manifest::{self, Invalid};
use super::pages::{self, Row, Update};
use super::schema::{self, Kind, Value};
use super::wire::{self, Listing, Outcome, Plugin, Reply, Source};
use super::{builtin, shelf, store};
use crate::i18n::{I18n, Paths};
use crate::jsondoc::{self, Json};
use std::path::PathBuf;

// English only: no Omarchy roster, no language file and no catalog root beside the compiled English.
fn english() -> I18n {
    I18n::load(Paths {
        omarchy: PathBuf::from("/nonexistent"),
        language_file: PathBuf::from("/nonexistent"),
        catalogs: Vec::new(),
    })
}

pub const CHECKSUMS: &str = r#"{"schemaVersion":1,"id":"mtorvik.checksums","name":"Checksums","version":"0.2.0",
"author":"mtorvik","license":"MIT","description":"Compute and verify a file's checksum from the file menu.",
"kinds":["menu-action"],"entryPoints":{"run":"bin/flea-checksums"},
"menuActions":[{"id":"verify","label":"Verify Checksum\u2026","glyph":"hash","when":{"minItems":1}}],
"access":["selection","exec:sha256sum","exec:sha1sum","exec:md5sum"],
"schema":[{"key":"sum","type":"choice","label":"Sum","options":[{"value":"sha256","label":"SHA-256"},{"value":"sha1","label":"SHA-1"},{"value":"md5","label":"MD5"}],"defaultValue":"sha256"},
{"key":"copy","type":"boolean","label":"Copy the sum to the clipboard","defaultValue":true}]}"#;

fn checksums(enabled: bool, failure: Option<Invalid>) -> Plugin {
    let m = manifest::parse(CHECKSUMS, false).unwrap();
    let settings = schema::settings(&m.schema, None);
    Plugin {
        manifest: m,
        source: Source::Git("https://github.com/mtorvik/flea-checksums".into()),
        enabled,
        failure,
        identity: String::new(),
        mark_path: String::new(),
        settings,
        shelf: None,
    }
}

fn builtins(state: &Json) -> Vec<Plugin> {
    builtin::manifests()
        .into_iter()
        .map(|(m, on)| Plugin {
            enabled: store::enabled(state, &m.id, on),
            source: Source::Builtin,
            failure: None,
            identity: String::new(),
            mark_path: String::new(),
            settings: Vec::new(),
            shelf: (m.id == builtin::SHELF).then(|| shelf::input(state, Vec::new())),
            manifest: m,
        })
        .collect()
}

fn refusal(text: &str) -> &'static str {
    manifest::parse(text, false).unwrap_err().code
}

#[test]
fn st2_a_manifest_reads_the_spec_example_and_its_schema() {
    let m = manifest::parse(CHECKSUMS, false).unwrap();
    assert_eq!(
        (
            m.id.as_str(),
            m.name.as_str(),
            m.version.as_str(),
            m.run.as_str()
        ),
        (
            "mtorvik.checksums",
            "Checksums",
            "0.2.0",
            "bin/flea-checksums"
        )
    );
    assert_eq!(
        m.glyph, "hash",
        "a row without its own SVG takes the glyph its block names"
    );
    assert_eq!(m.schema.len(), 2);
    assert!(
        matches!(&m.schema[0].kind, Kind::Choice { default, options, .. } if default == "sha256" && options.len() == 3)
    );
}

#[test]
fn st2_a_manifest_refuses_each_broken_shape_by_its_own_code() {
    let swap = |from: &str, to: &str| CHECKSUMS.replacen(from, to, 1);
    assert_eq!(refusal("{"), "json");
    assert_eq!(refusal("[]"), "json");
    assert_eq!(
        refusal(&swap("\"schemaVersion\":1", "\"schemaVersion\":2")),
        "schema_version"
    );
    assert_eq!(refusal(&swap("mtorvik.checksums", "Checksums")), "id");
    assert_eq!(
        refusal(&swap("mtorvik.checksums", "checksums")),
        "id",
        "an id is namespaced"
    );
    assert_eq!(
        refusal(&swap("mtorvik.checksums", "flea.checksums")),
        "reserved"
    );
    assert_eq!(
        refusal(&swap(
            "\"kinds\":[\"menu-action\"]",
            "\"kinds\":[\"window\"]"
        )),
        "kind"
    );
    assert_eq!(
        refusal(&swap(
            "\"kinds\":[\"menu-action\"]",
            "\"kinds\":[\"place\"]"
        )),
        "block"
    );
    assert_eq!(refusal(&swap("bin/flea-checksums", "../escape")), "run");
    assert_eq!(refusal(&swap("bin/flea-checksums", "/usr/bin/sh")), "run");
    assert_eq!(
        refusal(&swap(
            "\"entryPoints\":{\"run\":\"bin/flea-checksums\"},",
            ""
        )),
        "missing"
    );
    assert_eq!(
        refusal(&swap(
            "\"defaultValue\":\"sha256\"",
            "\"defaultValue\":\"crc\""
        )),
        "field"
    );
    assert_eq!(
        refusal(&swap("\"key\":\"copy\"", "\"key\":\"sum\"")),
        "field",
        "a key is declared once"
    );
    assert_eq!(
        refusal(&swap(
            "\"version\":\"0.2.0\"",
            &format!("\"version\":\"{}\"", "9".repeat(65))
        )),
        "long"
    );
    assert_eq!(
        refusal(&swap("\"kinds\":[\"menu-action\"]", "\"kinds\":[]")),
        "missing"
    );
    assert!(
        manifest::parse(&swap("mtorvik.checksums", "flea.checksums"), true).is_ok(),
        "only a built-in takes flea.*"
    );
}

#[test]
fn a_choice_option_carries_an_optional_swatch_through_the_wire_to_its_row() {
    let dotted = CHECKSUMS.replacen(
        r#""label":"SHA-1"}"#,
        r##""label":"SHA-1","swatch":"#3584E4"}"##,
        1,
    );
    let m = manifest::parse(&dotted, false).unwrap();
    assert!(
        matches!(&m.schema[0].kind, Kind::Choice { swatches, .. } if swatches == &[None, Some(0x3584e4), None])
    );
    for bad in ["#3584e", "3584e4", "#3584e4ff", "#zz84e4", "red"] {
        let broken = CHECKSUMS.replacen(
            r#""label":"SHA-1"}"#,
            &format!(r#""label":"SHA-1","swatch":"{bad}"}}"#),
            1,
        );
        assert_eq!(refusal(&broken), "field", "{bad}");
    }
    assert_eq!(
        refusal(&CHECKSUMS.replacen(r#""label":"MD5"}"#, r#""label":"MD5","swatch":7}"#, 1)),
        "field"
    );
    let settings = schema::settings(&m.schema, None);
    let source = Source::Git("https://github.com/mtorvik/flea-checksums".into());
    let plugin = Plugin {
        manifest: m,
        source,
        enabled: true,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings,
        shelf: None,
    };
    let line = wire::listing_line(&Listing {
        id: 4,
        plugins: vec![plugin],
    });
    let Ok(Reply::Listing(back)) = wire::parse(&line) else {
        panic!("{line}")
    };
    let rows = pages::page_rows(&back.plugins[0], &Update::Idle, &english());
    assert!(rows.iter().any(|row| matches!(row, Row::Choice { swatches, .. } if swatches == &[None, Some(0x3584e4), None])), "{rows:?}");
}

#[test]
fn st2_every_stored_value_is_clamped_on_read() {
    let field = schema::field(&jsondoc::parse(r#"{"key":"t","type":"integer","label":"T","min":2,"max":60,"step":5,"defaultValue":12}"#).unwrap()).unwrap();
    let at = |raw: &str| schema::clamp(&field, Some(&jsondoc::parse(raw).unwrap()));
    assert_eq!(at("1"), Value::Int(2));
    assert_eq!(
        at("600"),
        Value::Int(60),
        "max stays reachable off the step grid"
    );
    assert_eq!(
        at("13"),
        Value::Int(12),
        "a value lands on the nearest step"
    );
    assert_eq!(
        at("\"9\""),
        Value::Int(12),
        "a wrong type falls back to the default"
    );
    assert_eq!(schema::clamp(&field, None), Value::Int(12));
    let m = manifest::parse(CHECKSUMS, false).unwrap();
    let stored = jsondoc::parse(r#"{"sum":"crc","copy":"yes"}"#).unwrap();
    assert_eq!(
        schema::settings(&m.schema, Some(&stored)),
        vec![
            ("sum".into(), Value::Choice("sha256".into())),
            ("copy".into(), Value::Bool(true))
        ]
    );
    for bad in [
        r#"{"key":"x","type":"integer","label":"X","min":5,"max":1,"defaultValue":3}"#,
        r#"{"key":"x","type":"boolean","label":"X"}"#,
        r#"{"key":"x y","type":"boolean","label":"X","defaultValue":true}"#,
        r#"{"key":"x","type":"colour","label":"X","defaultValue":1}"#,
    ] {
        assert!(
            schema::field(&jsondoc::parse(bad).unwrap()).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn st2_the_shelf_switch_is_shelf_enabled_and_the_rest_ship_as_drawn() {
    let fresh = jsondoc::parse("{}").unwrap();
    let states: Vec<(String, bool)> = builtins(&fresh)
        .iter()
        .map(|p| (p.manifest.name.clone(), p.enabled))
        .collect();
    assert_eq!(
        states,
        [
            ("Shelf".into(), false),
            ("LocalSend".into(), true),
            ("Tailscale".into(), true),
            ("Dropbox".into(), true),
            ("AirDrop".into(), false),
            ("Flux".into(), true)
        ]
    );
    let on = jsondoc::parse(
        r#"{"shelf":{"enabled":true},"plugins":{"flea.dropbox":{"enabled":false}}}"#,
    )
    .unwrap();
    assert!(store::enabled(&on, builtin::SHELF, false));
    assert!(!store::enabled(&on, "flea.dropbox", true));
    assert!(
        !store::enabled(&fresh, "mtorvik.checksums", false),
        "an added plugin arrives off"
    );
    assert_eq!(
        wire::compact(&store::enable_patch(builtin::SHELF, true)),
        r#"{"shelf":{"enabled":true}}"#
    );
    assert_eq!(
        wire::compact(&store::enable_patch("a.b", false)),
        r#"{"plugins":{"a.b":{"enabled":false}}}"#
    );
    assert_eq!(
        wire::compact(&store::setting_patch("a.b", "n", &Value::Int(3))),
        r#"{"plugins":{"a.b":{"settings":{"n":3}}}}"#
    );
    assert_eq!(
        wire::compact(&store::setting_patch(
            builtin::SHELF,
            "rail",
            &Value::Choice("left".into())
        )),
        r#"{"shelf":{"rail":"left"}}"#
    );
    assert_eq!(
        wire::compact(&store::forget_patch("a.b")),
        r#"{"plugins":{"a.b":null}}"#
    );
}

mod failure_page;
mod wire_and_pages;
