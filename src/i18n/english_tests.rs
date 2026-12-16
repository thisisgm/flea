use super::tests::Fixture;
use super::I18n;
use std::collections::HashSet;

fn catalogs() -> Fixture {
    let f = Fixture::new();
    f.registry();
    f.write("config/omarchy/language", "en");
    f.write(
        "source/i18n/en/flea.json",
        r#"{"folder.empty":"Low priority","operation.failed":"Could not %1: %2"}"#,
    );
    f.write(
        "installed/i18n/en/flea.json",
        r#"{
            "folder.empty":"High priority \u2602",
            "app.name":"",
            "mime.markdown":"Markdown override",
            "items.count":{"one":"%1 widget","other":"%1 widgets"},
            "english.external":"External only",
            "english.reference":"omarchy:shell.common.search"
        }"#,
    );
    f.write(
        "omarchy/default/i18n/en/shell.json",
        r#"{"common.search":"Search here \u2603"}"#,
    );
    f.write(
        "omarchy/default/i18n/en/menu.json",
        r#"{"apps":{"label":"Installed apps"}}"#,
    );
    f
}

fn check_english(i: &I18n) {
    assert_eq!(i.language(), "en");
    assert!(i.translated.is_empty());
    assert!(i.omarchy_translated.is_empty());
    let watched: Vec<_> = i.watched_paths().collect();
    assert_eq!(watched.len(), 8);
    assert_eq!(watched.len(), watched.iter().collect::<HashSet<_>>().len());
    assert_eq!(i.tr("folder.empty"), "High priority \u{2602}");
    assert_eq!(i.tr("english.external"), "External only");
    assert_eq!(i.tr("app.name"), "app.name");
    assert_eq!(i.tr("english.reference"), "Search here \u{2603}");
    assert_eq!(i.tr("omarchy:menu.apps.label"), "Installed apps");
    assert_eq!(i.tr("omarchy:shell.common.cancel"), "Cancel");
    assert_eq!(
        i.tr_args("operation.failed", &["read", "denied"]),
        "Could not read: denied"
    );
    assert_eq!(i.trn("items.count", 1), "1 widget");
    assert_eq!(i.trn("items.count", 2), "2 widgets");
    assert_eq!(i.tr("mime.png"), "PNG image");
    assert_eq!(i.mime_comment("image/png"), None);
    assert_eq!(i.mime_comment("text/markdown"), Some("Markdown override"));
    let held = i.held_text();
    assert!(held.contains('\u{2602}') && held.contains('\u{2603}'));
}

#[test]
fn english_loads_external_catalogs_once_and_keeps_their_precedence() {
    let f = catalogs();
    check_english(&I18n::load(f.paths()));
}

#[test]
fn english_round_trip_reloads_both_catalogs_and_leaves_held_snapshots_intact() {
    let f = catalogs();
    let original = I18n::load(f.paths());
    f.write("config/omarchy/language", "de");
    f.write(
        "installed/i18n/de/flea.json",
        r#"{"folder.empty":"Leer","items.count":{"one":"%1 Stuck","other":"%1 Stucke"}}"#,
    );
    f.write(
        "omarchy/default/i18n/de/shell.json",
        r#"{"common.search":"Suchen"}"#,
    );
    let mut next = original.prepare_changed().unwrap();
    assert_eq!(next.language(), "de");
    assert_eq!(next.tr("folder.empty"), "Leer");
    assert_eq!(next.tr("english.external"), "External only");
    assert_eq!(next.tr("english.reference"), "Suchen");
    assert_eq!(next.tr("omarchy:menu.apps.label"), "Installed apps");
    assert_eq!(next.trn("items.count", 2), "2 Stucke");
    assert_eq!(next.mime_comment("text/markdown"), None);

    f.write("config/omarchy/language", "en");
    assert!(next.poll_changed());
    check_english(&next);
    check_english(&original);
    assert!(!next.poll_changed());
}

#[test]
fn verbatim_disk_english_skips_the_embedded_parse() {
    let f = Fixture::new();
    f.registry();
    f.write("source/i18n/en/flea.json", super::BUILTIN_ENGLISH);
    f.write(
        "installed/i18n/en/flea.json",
        r#"{"folder.empty":"Installed override"}"#,
    );

    super::catalog::PARSE_COUNT.set(0);
    let i = I18n::load(f.paths());
    assert_eq!(super::catalog::PARSE_COUNT.get(), 2);
    assert_eq!(i.tr("folder.empty"), "Installed override");
    assert_eq!(i.tr("mime.png"), "PNG image");
    assert!(i.builtin_english.is_empty());

    f.write("source/i18n/en/flea.json", r#"{"app.name":"Local name"}"#);
    super::catalog::PARSE_COUNT.set(0);
    let i = I18n::load(f.paths());
    assert_eq!(super::catalog::PARSE_COUNT.get(), 3);
    assert_eq!(i.tr("app.name"), "Local name");
    assert_eq!(i.tr("mime.png"), "PNG image");
    assert!(i.builtin_english.contains_key("mime.png"));
}
