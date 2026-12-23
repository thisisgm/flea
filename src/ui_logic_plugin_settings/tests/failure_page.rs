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
