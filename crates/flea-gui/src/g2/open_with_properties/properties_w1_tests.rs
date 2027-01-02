//! Wave 1 deterministic card-level regression tests: phase-gated replies, stopped(), non-UTF-8 sanitization, and de/ar localization.
use super::properties::Properties;
use super::shell::{Block, Card, Fact, Ink};
use super::tests::{english, notes, sent};
use flea::i18n::{I18n, Paths};
use flea::jsondoc::parse;
use std::path::Path;

fn catalog(code: &str) -> I18n {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    I18n::load_with_session(
        Paths {
            omarchy: root.join("nonexistent-omarchy"),
            language_file: root.join("nonexistent-language"),
            catalogs: vec![root.join("i18n")],
        },
        vec![
            ("LC_ALL".into(), format!("{code}.UTF-8")),
            ("LANG".into(), format!("{code}.UTF-8")),
            ("LANGUAGE".into(), code.into()),
        ],
    )
}

fn facts_of(card: &Card) -> Vec<(&str, &str, &str)> {
    card.body
        .iter()
        .flat_map(|block| match block {
            Block::Facts(facts) => facts.as_slice(),
            _ => &[],
        })
        .filter_map(|fact| match fact {
            Fact::Text { name, value, tail } => {
                Some((name.as_str(), value.as_str(), tail.as_str()))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn gate2_phase_gating_rejects_duplicate_starts_post_terminal_progress_and_extra_media() {
    let i18n = english();
    let (mut dir, _) = Properties::open(9, 1, &[0], 0);
    let snap = parse(r#"{"op":"snapshot","id":9,"ok":true}"#).unwrap();
    assert_eq!(
        sent(&dir.reply(&i18n, &snap)),
        [r#"{"c":"menuaction","op":"properties","id":9}"#]
    );
    // Duplicate snapshot must not ask properties twice.
    assert!(dir.reply(&i18n, &snap).is_empty());

    let props =
        parse(r#"{"op":"properties","id":9,"ok":true,"directory":true,"path":"/d","bytes":4096}"#)
            .unwrap();
    assert_eq!(
        sent(&dir.reply(&i18n, &props)),
        [r#"{"c":"menuaction","op":"contents","id":9}"#]
    );
    // Duplicate directory properties after Shown::One must NOT restart contents.
    assert!(dir.reply(&i18n, &props).is_empty());

    // Progress then done; post-terminal progress must NOT reopen counting or overwrite done state.
    let prog = parse(
        r#"{"op":"contents","id":9,"ok":true,"bytes":200,"items":3,"done":false,"partial":false}"#,
    )
    .unwrap();
    dir.reply(&i18n, &prog);
    let done = parse(
        r#"{"op":"contents","id":9,"ok":true,"bytes":500,"items":5,"done":true,"partial":false}"#,
    )
    .unwrap();
    dir.reply(&i18n, &done);
    let settled = dir.card(&i18n);
    assert!(dir.reply(&i18n, &prog).is_empty());
    assert!(dir.reply(&i18n, &props).is_empty());
    assert_eq!(
        dir.card(&i18n),
        settled,
        "terminal directory walk is absorbing"
    );

    // Regular file asks media once; accepts one facts reply; ignores a second facts reply.
    let (mut file, _) = Properties::open(10, 1, &[0], 0);
    let snap10 = parse(r#"{"op":"snapshot","id":10,"ok":true}"#).unwrap();
    assert_eq!(
        sent(&file.reply(&i18n, &snap10)),
        [r#"{"c":"menuaction","op":"properties","id":10}"#]
    );
    let file_props = parse(r#"{"op":"properties","id":10,"ok":true,"path":"/f.mp4","kind":"File","bytes":10,"modified":1758835200,"mode":"0644","owner":"gm","uid":1000,"gid":1000}"#).unwrap();
    assert_eq!(
        sent(&file.reply(&i18n, &file_props)),
        [r#"{"c":"menuaction","op":"facts","id":10}"#]
    );
    let media1 =
        parse(r#"{"op":"facts","id":10,"ok":true,"vcodec":"h264","acodec":"aac","bps":1000000}"#)
            .unwrap();
    file.reply(&i18n, &media1);
    let media2 =
        parse(r#"{"op":"facts","id":10,"ok":true,"vcodec":"vp9","acodec":"opus","bps":9000000}"#)
            .unwrap();
    file.reply(&i18n, &media2);
    let card = file.card(&i18n);
    assert!(
        facts_of(&card)
            .iter()
            .any(|(n, v, _)| *n == "Codecs" && v.contains("H.264")),
        "first media reply kept"
    );
    assert!(
        !facts_of(&card).iter().any(|(_, v, _)| v.contains("VP9")),
        "second media reply rejected"
    );

    // Aggregate multi-select terminal state is absorbing.
    let (mut many, _) = Properties::open(11, 1, &[0, 1], 0);
    let snap11 = parse(r#"{"op":"snapshot","id":11,"ok":true}"#).unwrap();
    assert_eq!(
        sent(&many.reply(&i18n, &snap11)),
        [r#"{"c":"menuaction","op":"properties","id":11}"#]
    );
    let done_many = parse(r#"{"op":"properties","id":11,"ok":true,"kinds":"2 files","bytes":100,"done":true,"partial":false}"#).unwrap();
    many.reply(&i18n, &done_many);
    let settled_many = many.card(&i18n);
    let late_many = parse(r#"{"op":"properties","id":11,"ok":true,"kinds":"2 files","bytes":50,"done":false,"partial":false}"#).unwrap();
    many.reply(&i18n, &late_many);
    assert_eq!(many.card(&i18n), settled_many);
}

#[test]
fn r2_premature_properties_replies_before_snapshot_ack_are_ignored() {
    let i18n = english();
    // 1. Single-file card ignores premature success and failure before snapshot ack, then settles cleanly after ack.
    let (mut file, _) = Properties::open(30, 1, &[0], 0);
    let working = file.card(&i18n);
    let early_ok = parse(r#"{"op":"properties","id":30,"ok":true,"path":"/f.mp4","kind":"File","bytes":10,"modified":1758835200,"mode":"0644","owner":"gm","uid":1000,"gid":1000}"#).unwrap();
    let early_err = parse(r#"{"op":"properties","id":30,"ok":false,"error":"stale"}"#).unwrap();
    assert!(file.reply(&i18n, &early_ok).is_empty());
    assert!(!file.ready() && file.card(&i18n) == working);
    assert!(file.reply(&i18n, &early_err).is_empty());
    assert!(!file.ready() && file.card(&i18n) == working);
    // Snapshot ack advances asked=true, requests properties, and real properties reply now settles and asks facts.
    let ack = parse(r#"{"op":"snapshot","id":30,"ok":true}"#).unwrap();
    assert_eq!(
        sent(&file.reply(&i18n, &ack)),
        [r#"{"c":"menuaction","op":"properties","id":30}"#]
    );
    assert_eq!(
        sent(&file.reply(&i18n, &early_ok)),
        [r#"{"c":"menuaction","op":"facts","id":30}"#]
    );
    assert!(file.ready());

    // 2. Multi-select card ignores premature aggregate/cancel/refusal before snapshot refusal, then honors snapshot refusal.
    let (mut many, _) = Properties::open(31, 1, &[0, 1], 0);
    let working_many = many.card(&i18n);
    for early in [
        r#"{"op":"properties","id":31,"ok":true,"kinds":"2 files","bytes":100,"done":true,"partial":false}"#,
        r#"{"op":"properties","id":31,"ok":true,"cancelled":true}"#,
        r#"{"op":"properties","id":31,"ok":false,"error":"premature"}"#,
    ] {
        assert!(many.reply(&i18n, &parse(early).unwrap()).is_empty());
        assert!(!many.ready() && many.card(&i18n) == working_many);
    }
    let refused =
        parse(r#"{"op":"snapshot","id":31,"ok":false,"error":"snapshot refused"}"#).unwrap();
    assert!(many.reply(&i18n, &refused).is_empty());
    assert!(many.ready());
    assert_eq!(
        notes(&many.card(&i18n)),
        [("snapshot refused".into(), Ink::Error)]
    );
}

#[test]
fn gate2_stopped_handles_initial_active_walk_optional_media_and_aggregate() {
    let i18n = english();
    // 1. Initial load stopped -> localized refusal, ready == true.
    let (mut asking, _) = Properties::open(1, 1, &[0], 0);
    asking.stopped(&i18n);
    assert!(asking.ready());
    assert_eq!(
        notes(&asking.card(&i18n)),
        [(
            i18n.tr("dialogs.file.properties.err_menu_stopped"),
            Ink::Error
        )]
    );

    // 2. Active folder walk stopped after progress -> settles partial at last floor, no counting tail, concise reason note.
    let (mut walking, _) = Properties::open(2, 1, &[0], 0);
    walking.reply(
        &i18n,
        &parse(r#"{"op":"snapshot","id":2,"ok":true}"#).unwrap(),
    );
    walking.reply(
        &i18n,
        &parse(r#"{"op":"properties","id":2,"ok":true,"directory":true,"path":"/d","bytes":4096}"#)
            .unwrap(),
    );
    walking.reply(&i18n, &parse(r#"{"op":"contents","id":2,"ok":true,"bytes":2048,"items":7,"done":false,"partial":false}"#).unwrap());
    walking.stopped(&i18n);
    let card = walking.card(&i18n);
    let size = facts_of(&card)
        .into_iter()
        .find(|(n, _, _)| *n == "Size")
        .unwrap();
    assert_eq!(size.1, "\u{2265} 2.0 kB (2,048 bytes)");
    assert!(size.2.is_empty(), "counting tail cleared on stopped");
    assert_eq!(
        notes(&card),
        [(i18n.tr("dialogs.file.properties.err_stopped"), Ink::Error)]
    );

    // 3. Optional media pending -> stopped retains valid file facts with no refusal note.
    let (mut media, _) = Properties::open(3, 1, &[0], 0);
    media.reply(
        &i18n,
        &parse(r#"{"op":"snapshot","id":3,"ok":true}"#).unwrap(),
    );
    media.reply(&i18n, &parse(r#"{"op":"properties","id":3,"ok":true,"path":"/f.txt","kind":"File","bytes":42,"modified":1758835200,"mode":"0644","owner":"gm","uid":1000,"gid":1000}"#).unwrap());
    media.stopped(&i18n);
    let mcard = media.card(&i18n);
    assert!(
        notes(&mcard).is_empty(),
        "optional media failure retains valid facts quietly"
    );
    assert!(facts_of(&mcard)
        .iter()
        .any(|(n, v, _)| *n == "Path" && *v == "/f.txt"));
}

#[test]
fn gate5_non_utf8_exact_paths_and_targets_strip_transport_suffix_and_localize_de_ar() {
    let i18n = english();
    let (mut props, _) = Properties::open(20, 1, &[0], 0);
    props.reply(
        &i18n,
        &parse(r#"{"op":"snapshot","id":20,"ok":true}"#).unwrap(),
    );
    let raw = "{\"op\":\"properties\",\"id\":20,\"ok\":true,\"path\":\"/d/col\u{fffd}\\u0000636f6cff\",\"kind\":\"Symbolic link\",\"symlink\":true,\"target\":\"/t/bad\u{fffd}\\u0000626164fe\",\"targetExists\":false,\"bytes\":12,\"modified\":1758835200,\"mode\":\"0777\",\"owner\":\"gm\",\"uid\":1000,\"gid\":1000}";
    props.reply(&i18n, &parse(raw).unwrap());
    let card = props.card(&i18n);
    let pairs = facts_of(&card);
    let path = pairs.iter().find(|(n, _, _)| *n == "Path").unwrap().1;
    let target = pairs.iter().find(|(n, _, _)| *n == "Link target").unwrap();
    assert!(
        !path.as_bytes().contains(&0) && !path.contains("636f6cff"),
        "{path:?}"
    );
    assert_eq!(path, "/d/col\u{fffd}");
    assert!(
        !target.1.as_bytes().contains(&0) && !target.1.contains("626164fe"),
        "{target:?}"
    );
    assert_eq!(target.1, "/t/bad\u{fffd}");
    assert_eq!(target.2, " \u{b7} target missing");

    // German & Arabic multi-select card renders localized kinds, shared sanitized Location, and localized dates.
    let multi = parse("{\"op\":\"properties\",\"id\":21,\"ok\":true,\"kindCounts\":{\"folder\":2,\"image\":3},\"kinds\":\"2 folders, 3 images\",\"parent\":\"/d/p\u{fffd}\\u000070ff\",\"bytes\":5000,\"newestEpoch\":1758835200,\"oldestEpoch\":1750000000,\"partial\":false,\"done\":true}").unwrap();
    for (lang, forbidden) in [("de", "folders"), ("ar", "images")] {
        let cat = catalog(lang);
        let (mut many, _) = Properties::open(21, 1, &[0, 1, 2, 3, 4], 0);
        many.reply(
            &cat,
            &parse(r#"{"op":"snapshot","id":21,"ok":true}"#).unwrap(),
        );
        many.reply(&cat, &multi);
        let mcard = many.card(&cat);
        let mpairs = facts_of(&mcard);
        let all_values: String = mpairs
            .iter()
            .map(|(_, v, _)| *v)
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(!all_values.contains(forbidden), "{lang}: {all_values}");
        assert!(
            !all_values.as_bytes().contains(&0) && !all_values.contains("70ff"),
            "{lang}: {all_values:?}"
        );
    }
}
