use super::{tests::Fixture, *};

fn session(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(key, value)| ((*key).into(), (*value).into())).collect()
}

#[test]
fn standalone_messages_and_numeric_categories_reach_the_loaded_locale() {
    let f = Fixture::new();
    f.write("source/i18n/ja/flea.json", "{}");
    let mixed = session(&[("LANG", "en_US.UTF-8"), ("LC_MESSAGES", "ja_JP.UTF-8"), ("LC_NUMERIC", "C")]);
    let i = I18n::load_with_session(f.paths(), mixed);
    assert_eq!(i.language(), "ja");
    assert_eq!(i.locale().glibc_locale, "ja_JP.UTF-8");
    assert_eq!(i.locale().format_count(1_234), "1234");

    // C needs no generated locale and strips English grouping only if LC_MESSAGES supplies LC_NUMERIC.
    let messages_only = I18n::load_with_session(f.paths(), session(&[("LC_MESSAGES", "C")]));
    assert_eq!(messages_only.language(), "en");
    assert_eq!(messages_only.locale().format_count(1_234), "1234");
    let no_session_locale = I18n::load_with_session(f.paths(), Vec::new());
    assert_eq!(no_session_locale.locale().format_count(1_234), "1,234");
}

#[test]
fn standalone_norwegian_sessions_use_the_shipped_no_catalog_and_words() {
    let f = Fixture::new();
    f.write("source/i18n/no/flea.json", r#"{"folder.empty":"Denne mappen er tom"}"#);
    for lang in ["nb_NO.UTF-8", "nn_NO.UTF-8"] {
        let i = I18n::load_with_session(f.paths(), session(&[("LANG", lang)]));
        assert_eq!(i.language(), "no", "{lang}");
        assert_eq!(i.tr("folder.empty"), "Denne mappen er tom", "{lang}");
        assert_eq!(i.tr("dialogs.file.cancel"), "Avbryt", "{lang}");
        assert_eq!(i.locale().glibc_locale, lang);
    }
}

#[test]
fn standalone_shared_labels_are_translated_and_omarchy_keeps_its_words() {
    let f = Fixture::new();
    f.write("source/i18n/de/flea.json", r#"{"dialogs.file.cancel":"omarchy:shell.common.cancel"}"#);
    f.write("config/omarchy/language", "de");
    let standalone = I18n::load_with_session(f.paths(), session(&[("LANG", "de_DE.UTF-8")]));
    assert_eq!(standalone.language(), "de");
    assert_eq!(standalone.tr("dialogs.file.cancel"), "Abbrechen");
    assert_eq!(standalone.tr("dialogs.file.apply"), "Anwenden");
    assert_eq!(standalone.tr("omarchy:keybindings.Mute"), "Stummschalten");

    let missing_registry = I18n::load(f.paths());
    assert_eq!(missing_registry.language(), "en");
    assert_eq!(missing_registry.tr("dialogs.file.cancel"), "Cancel");

    f.registry();
    f.write("omarchy/default/i18n/en/shell.json", r#"{"common.cancel":"Cancel"}"#);
    f.write("omarchy/default/i18n/de/shell.json", r#"{"common.cancel":"Verwerfen"}"#);
    let omarchy = I18n::load_with_session(f.paths(), vec![("LANG".into(), "en_US.UTF-8".into())]);
    assert_eq!(omarchy.language(), "de");
    assert_eq!(omarchy.tr("dialogs.file.cancel"), "Verwerfen");
    assert_eq!(omarchy.tr("dialogs.file.apply"), "Apply");
}

#[test]
fn standalone_shared_labels_cover_every_shipped_translation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
    let locales = locale::from_catalogs(&[root]);
    assert!(locales.iter().any(|l| l.code == "de"));
    for locale in locales.into_iter().filter(|l| l.code != "en") {
        let words = desktop_words::for_locale(&locale.code).unwrap_or_else(|| panic!("{}", locale.code));
        assert_eq!(words.len(), OMARCHY_ENGLISH.len(), "{}", locale.code);
        for (reference, _) in OMARCHY_ENGLISH {
            assert!(desktop_words::word(&locale.code, reference).is_some_and(|word| !word.trim().is_empty()),
                "{}:{reference}", locale.code);
        }
    }
}
