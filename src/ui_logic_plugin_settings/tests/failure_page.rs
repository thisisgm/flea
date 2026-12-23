//! The page of a plugin that could not run.
use super::*;

#[test]
fn a_failed_plugins_page_says_why_and_draws_no_blank_description() {
    let i18n = english();
    let mut broken = checksums(false, Some(Invalid::new("manifest", "mtorvik.checksums")));
    broken.manifest.description.clear();
    let rows = pages::page_rows(&broken, &Update::Idle, &i18n);
    assert_eq!(
        rows[0],
        Row::Failure {
            text: "mtorvik.checksums has no readable manifest.json".into()
        }
    );
    assert!(!rows
        .iter()
        .any(|row| matches!(row, Row::Description { .. })));
    assert!(!rows[0].focusable());
    let stalled = checksums(true, Some(Invalid::new("start", "bin/flea-checksums")));
    let rows = pages::page_rows(&stalled, &Update::Idle, &i18n);
    assert!(matches!(&rows[0], Row::Description { text } if !text.is_empty()));
    assert_eq!(
        rows[1],
        Row::Failure {
            text: "bin/flea-checksums did not answer hello within five seconds".into()
        }
    );
    let well = pages::page_rows(&checksums(true, None), &Update::Idle, &i18n);
    assert!(!well.iter().any(|row| matches!(row, Row::Failure { .. })));
}

#[test]
fn the_list_tells_a_manifest_it_cannot_read_from_a_plugin_that_did_not_start() {
    let i18n = english();
    let word = |code| pages::failure_word(&checksums(true, Some(Invalid::new(code, "x"))), &i18n);
    for code in ["json", "manifest", "missing", "schema_version", "kind"] {
        assert_eq!(word(code).as_deref(), Some("invalid manifest"), "{code}");
    }
    for code in ["start", "exec", "busy", "duplicate"] {
        assert_eq!(word(code).as_deref(), Some("failed to start"), "{code}");
    }
    assert_eq!(pages::failure_word(&checksums(true, None), &i18n), None);
}

#[test]
fn a_plugin_of_unknown_origin_keeps_remove_behind_a_rule_and_no_empty_source() {
    let i18n = english();
    let mut stray = checksums(false, Some(Invalid::new("json", "line 3")));
    stray.source = Source::Unknown;
    let rows = pages::page_rows(&stray, &Update::Idle, &i18n);
    assert!(rows.iter().all(|row| row.id() != "plugins.source"));
    let [.., before, last] = &rows[..] else {
        panic!("{rows:?}")
    };
    assert_eq!(*before, Row::Rule);
    assert_eq!(last.id(), pages::REMOVE_ID);
    stray.source = Source::Folder("/home/gm/dev/checksums".into());
    let rows = pages::page_rows(&stray, &Update::Idle, &i18n);
    assert!(rows.iter().any(|row| row.id() == "plugins.source"));
    assert!(!rows.contains(&Row::Rule));
}
