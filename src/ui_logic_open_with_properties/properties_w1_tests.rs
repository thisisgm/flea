// Wave 1 deterministic regression tests for truthful totals, u64 precision, metadata, symlinks, and localization.
use super::english;
use super::properties::*;
use crate::i18n::{I18n, Paths};
use crate::jsondoc::parse;
use std::path::Path;

fn catalog(code: &str) -> I18n {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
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

#[test]
fn gate4_truthful_totals_cover_empty_unobserved_partial_zero_positive_and_settled() {
    let i18n = english();
    let folder = Facts {
        directory: true,
        bytes: 4096,
        ..Facts::default()
    };

    // Unobserved walk: Unknown for both Size and Contains, one progress phrase on Size only.
    let first = begin(&folder);
    assert!(!first.observed);
    let first_size = size(&i18n, folder.bytes, Some(first));
    let first_contains = contains(&i18n, Some(first)).unwrap();
    assert_eq!(first_size.value, "Unknown");
    assert_eq!(first_size.tail, " \u{b7} counting\u{2026}");
    assert_eq!(first_contains.value, "Unknown");
    assert!(first_contains.tail.is_empty(), "one counting phrase only");

    // Partial zero (denied subtree / stuck mount / disconnected worker): Unknown, no tail after settlement.
    let partial_zero = next(
        first,
        &parse(r#"{"ok":true,"bytes":0,"items":0,"partial":true,"done":true}"#).unwrap(),
    );
    assert_eq!(
        size(&i18n, folder.bytes, Some(partial_zero)).value,
        "Unknown"
    );
    assert!(size(&i18n, folder.bytes, Some(partial_zero))
        .tail
        .is_empty());
    assert_eq!(
        contains(&i18n, Some(partial_zero)).unwrap().value,
        "Unknown"
    );
    assert!(contains(&i18n, Some(partial_zero)).unwrap().tail.is_empty());

    // Exact zero ONLY on complete non-partial walk.
    let empty_done = next(
        first,
        &parse(r#"{"ok":true,"bytes":0,"items":0,"partial":false,"done":true}"#).unwrap(),
    );
    assert_eq!(
        size(&i18n, folder.bytes, Some(empty_done)).value,
        "0 B (0 bytes)"
    );
    assert_eq!(contains(&i18n, Some(empty_done)).unwrap().value, "0 items");

    // Positive partial uses inclusive lower bound (>=) and non-decreasing floor.
    let step1 = next(
        first,
        &parse(r#"{"ok":true,"bytes":5000,"items":4,"partial":false,"done":false}"#).unwrap(),
    );
    let regressed = next(
        step1,
        &parse(r#"{"ok":true,"bytes":1200,"items":1,"partial":true,"done":true}"#).unwrap(),
    );
    assert_eq!(regressed.bytes, 5000, "floor must never decrease");
    assert_eq!(regressed.items, 4, "item floor must never decrease");
    assert_eq!(
        size(&i18n, folder.bytes, Some(regressed)),
        Line {
            value: "\u{2265} 5.0 kB (5,000 bytes)".into(),
            tail: String::new(),
        }
    );
    assert_eq!(
        contains(&i18n, Some(regressed)).unwrap(),
        Line {
            value: "\u{2265} 4 items".into(),
            tail: String::new(),
        }
    );

    // Terminal walk is absorbing: late progress cannot reopen counting.
    let late = next(
        regressed,
        &parse(r#"{"ok":true,"bytes":9000,"items":9,"partial":false,"done":false}"#).unwrap(),
    );
    assert_eq!(late, regressed);
}

#[test]
fn gate4_exact_u64_precision_past_f64_and_i64_limits() {
    let i18n = english();
    let past_f64: u64 = (1u64 << 53) + 1; // 9_007_199_254_740_993
    let past_i64: u64 = (i64::MAX as u64) + 1; // 9_223_372_036_854_775_808

    let reply_f64 = parse(&format!(
        r#"{{"path":"/big","kind":"File","bytes":{past_f64}}}"#
    ))
    .unwrap();
    let facts_f64 = Facts::from_reply(&reply_f64);
    assert_eq!(facts_f64.bytes, past_f64);
    assert!(
        size(&i18n, facts_f64.bytes, None)
            .value
            .contains("9,007,199,254,740,993 bytes"),
        "{}",
        size(&i18n, facts_f64.bytes, None).value
    );

    let reply_i64 = parse(&format!(
        r#"{{"kinds":"2 files","bytes":{past_i64},"partial":false,"done":true}}"#
    ))
    .unwrap();
    let sev = Several::from_reply(&reply_i64);
    assert_eq!(sev.bytes, past_i64);
    let combined = several_pairs(&i18n, &sev)
        .into_iter()
        .find(|p| p.name == Name::Own(Label::Combined))
        .unwrap();
    assert!(
        !combined.line.value.contains('-')
            && combined
                .line
                .value
                .contains("9,223,372,036,854,775,808 bytes"),
        "unsigned u64 grouping must never wrap negative: {}",
        combined.line.value
    );

    let huge_walk = Walk {
        bytes: past_i64,
        items: past_i64,
        partial: false,
        done: true,
        observed: true,
    };
    let contains_line = contains(&i18n, Some(huge_walk)).unwrap();
    assert!(
        !contains_line.value.contains('-')
            && contains_line.value.contains("9,223,372,036,854,775,808"),
        "{}",
        contains_line.value
    );
}

#[test]
fn gate4_and_5_metadata_symlinks_epoch0_and_multi_select_localization() {
    let i18n = english();
    // Birth -> Created, photo w x h -> Dimensions, epoch-0 modified omitted, broken symlink cue.
    let raw = parse(
        r#"{"path":"/fx/shot.jpg","kind":"File","bytes":100,"modified":0,"birth":1750000000,"mode":"0644","owner":"gm","uid":1000,"gid":1000,"photo":{"make":"Canon","model":"Canon EOS R6","w":6000,"h":4000}}"#,
    )
    .unwrap();
    let f = Facts::from_reply(&raw);
    assert!(f.modified.is_none(), "epoch-0 sentinel is omitted");
    assert_eq!(f.birth, Some(1_750_000_000));
    let extras = media_pairs(&i18n, &f, None);
    assert!(
        extras
            .iter()
            .any(|(k, v)| k == "Dimensions" && v == "6000 \u{d7} 4000"),
        "photo w x h must render Dimensions: {extras:?}"
    );
    let shown = pairs(&i18n, &f, None, &extras, "JPEG image");
    assert!(shown.iter().any(|p| p.name == Name::Own(Label::Created)));
    assert!(!shown.iter().any(|p| p.name == Name::Own(Label::Modified)));

    // Broken symlink reports missing target cue without failing card; unreadable target falls back to Unknown.
    let broken = Facts::from_reply(
        &parse(r#"{"path":"/fx/bad","kind":"Symbolic link","symlink":true,"target":"/missing","targetExists":false,"bytes":8,"modified":1758835200,"mode":"0777","owner":"gm","uid":1000,"gid":1000}"#).unwrap(),
    );
    let link_pair = pairs(&i18n, &broken, None, &[], "")
        .into_iter()
        .find(|p| p.name == Name::Own(Label::LinkTarget))
        .unwrap();
    assert_eq!(link_pair.line.value, "/missing");
    assert_eq!(link_pair.line.tail, " \u{b7} target missing");

    let unreadable = Facts::from_reply(
        &parse(r#"{"path":"/fx/u","kind":"Symbolic link","symlink":true,"target":"","targetExists":null,"targetUnreadable":true,"bytes":8,"modified":1758835200,"mode":"0777","owner":"gm","uid":1000,"gid":1000}"#).unwrap(),
    );
    let u_pair = pairs(&i18n, &unreadable, None, &[], "")
        .into_iter()
        .find(|p| p.name == Name::Own(Label::LinkTarget))
        .unwrap();
    assert_eq!(u_pair.line.value, "Unknown");
    assert!(u_pair.line.tail.is_empty());

    // German & Arabic localized multi-select kinds, dates, shared parent Location, and not-responding refusal.
    let multi = parse(
        r#"{"kindCounts":{"folder":2,"image":4,"video":1},"kinds":"2 folders, 4 images, 1 video","parent":"/files/proj","bytes":52300000,"newestEpoch":1758835200,"oldestEpoch":1750000000,"partial":false,"done":true}"#,
    )
    .unwrap();
    let sev = Several::from_reply(&multi);

    let de = catalog("de");
    let de_pairs = several_pairs(&de, &sev);
    let de_kinds = &de_pairs
        .iter()
        .find(|p| p.name == Name::Own(Label::Kinds))
        .unwrap()
        .line
        .value;
    assert!(
        de_kinds.contains("Ordner") && de_kinds.contains("Bilder") && !de_kinds.contains("folders"),
        "German kinds must be localized: {de_kinds}"
    );
    assert!(de_pairs
        .iter()
        .any(|p| p.name == Name::Own(Label::Location) && p.line.value == "/files/proj"));
    assert!(refusal(&de, "/mnt/nas is not responding.").contains("antwortet nicht"));
    assert!(refusal(&de, "/mnt/nas is not responding.").contains("/mnt/nas"));

    let ar = catalog("ar");
    let ar_pairs = several_pairs(&ar, &sev);
    let ar_kinds = &ar_pairs
        .iter()
        .find(|p| p.name == Name::Own(Label::Kinds))
        .unwrap()
        .line
        .value;
    assert!(
        !ar_kinds.contains("folders") && !ar_kinds.contains("images") && !ar_kinds.is_empty(),
        "Arabic kinds must be localized: {ar_kinds}"
    );
    let ar_newest = &ar_pairs
        .iter()
        .find(|p| p.name == Name::Own(Label::Newest))
        .unwrap()
        .line
        .value;
    assert!(!ar_newest.is_empty());
    assert!(refusal(&ar, "/mnt/nas is not responding.").contains("/mnt/nas"));
}
