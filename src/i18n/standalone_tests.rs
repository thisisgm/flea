use super::{tests::Fixture, *};

fn session(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).into(), (*value).into()))
        .collect()
}

#[test]
fn standalone_messages_and_numeric_categories_reach_the_loaded_locale() {
    let f = Fixture::new();
    f.write("source/i18n/ja/flea.json", "{}");
    let mixed = session(&[
        ("LANG", "en_US.UTF-8"),
        ("LC_MESSAGES", "ja_JP.UTF-8"),
        ("LC_NUMERIC", "C"),
    ]);
    let i = I18n::load_with_session(f.paths(), mixed);
    assert_eq!(i.language(), "ja");
    assert_eq!(i.locale().glibc_locale, "ja_JP.UTF-8");
    assert_eq!(i.locale().format_count(1_234), "1234");

    // C needs no generated locale. It strips grouping when LC_MESSAGES supplies LC_NUMERIC.
    let messages_only = I18n::load_with_session(f.paths(), session(&[("LC_MESSAGES", "C")]));
    assert_eq!(messages_only.language(), "en");
    assert_eq!(messages_only.locale().format_count(1_234), "1234");
    let no_session_locale = I18n::load_with_session(f.paths(), Vec::new());
    assert_eq!(no_session_locale.locale().format_count(1_234), "1,234");
}

#[test]
fn standalone_norwegian_sessions_use_the_shipped_no_catalog_and_words() {
    let f = Fixture::new();
    f.write(
        "source/i18n/no/flea.json",
        r#"{"folder.empty":"Denne mappen er tom"}"#,
    );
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
    f.write(
        "source/i18n/de/flea.json",
        r#"{"dialogs.file.cancel":"omarchy:shell.common.cancel"}"#,
    );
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
    f.write(
        "omarchy/default/i18n/en/shell.json",
        r#"{"common.cancel":"Cancel"}"#,
    );
    f.write(
        "omarchy/default/i18n/de/shell.json",
        r#"{"common.cancel":"Verwerfen"}"#,
    );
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
        let words =
            desktop_words::for_locale(&locale.code).unwrap_or_else(|| panic!("{}", locale.code));
        assert_eq!(words.len(), OMARCHY_ENGLISH.len(), "{}", locale.code);
        for (reference, _) in OMARCHY_ENGLISH {
            assert!(
                desktop_words::word(&locale.code, reference)
                    .is_some_and(|word| !word.trim().is_empty()),
                "{}:{reference}",
                locale.code,
            );
        }
    }
}

#[test]
fn standalone_language_persists_and_omarchy_keeps_its_own_selection() {
    let f = Fixture::new();
    f.write("source/i18n/de/flea.json", "{}");
    f.write("source/i18n/ja/flea.json", "{}");
    f.write("config/omarchy/language", "en\n");
    let preference = f.path("config/flea/language");
    let load = || {
        I18n::load_for_session(
            f.paths(),
            Some(session(&[("LANG", "ja_JP.UTF-8")])),
            Some(preference.clone()),
        )
    };
    let mut catalog = load();
    assert!(catalog.can_set_language());
    assert!(!preference.exists());
    assert_eq!(catalog.language(), "ja");
    use crate::ui_logic_settings_pages::{about, rows::Kind, Text};
    catalog.set_language("en").unwrap();
    assert!(catalog.poll_changed());
    let row = about::language_row(&catalog).unwrap();
    assert_eq!(row.kind, Kind::Action);
    assert_eq!(row.id, "openLanguage");
    assert_eq!(row.value, Text::data("English"));
    assert!(catalog.set_language("invalid").is_err());
    catalog.set_language("de").unwrap();
    assert!(catalog.poll_changed());
    assert_eq!(catalog.language(), "de");
    assert_eq!(load().language(), "de");
    assert_eq!(
        about::language_row(&catalog).unwrap().value,
        Text::data("Deutsch"),
    );

    f.registry();
    let mut omarchy = load();
    assert!(!omarchy.can_set_language());
    assert!(about::language_row(&omarchy).is_none());
    assert!(omarchy.set_language("de").is_err());
    assert_eq!(omarchy.language(), "en");
    f.write("config/omarchy/language", "de\n");
    assert!(omarchy.poll_changed());
    assert_eq!(omarchy.language(), "de");
}

#[test]
fn a_symlinked_language_preference_updates_its_target() {
    let f = Fixture::new();
    f.write("source/i18n/de/flea.json", "{}");
    f.write("config/dotfiles/language", "en\n");
    let preference = f.path("config/flea/language");
    std::fs::create_dir_all(preference.parent().unwrap()).unwrap();
    let target = Path::new("../dotfiles/language");
    std::os::unix::fs::symlink(target, &preference).unwrap();

    let mut catalog = I18n::load_for_session(
        f.paths(),
        Some(session(&[("LANG", "en_US.UTF-8")])),
        Some(preference.clone()),
    );
    assert_eq!(catalog.language(), "en");
    catalog.set_language("de").unwrap();
    assert_eq!(std::fs::read_link(&preference).unwrap(), target);
    assert_eq!(
        std::fs::read_to_string(f.path("config/dotfiles/language")).unwrap(),
        "de\n",
    );
    assert!(catalog.poll_changed());
    assert_eq!(catalog.language(), "de");
}

#[test]
fn a_symlinked_language_preference_refuses_invalid_targets_and_non_regular_paths() {
    for raw_target in [
        "../dotfiles/language",
        "../dotfiles/",
        "../dotfiles/.",
        "../dotfiles/../sentinel",
        "../missing/language",
    ] {
        let f = Fixture::new();
        f.write("source/i18n/de/flea.json", "{}");
        f.write("config/dotfiles", "KEEP_ME");
        f.write("config/sentinel", "STAY_PUT");
        let preference = f.path("config/flea/language");
        std::fs::create_dir_all(preference.parent().unwrap()).unwrap();
        let target = Path::new(raw_target);
        std::os::unix::fs::symlink(target, &preference).unwrap();

        let catalog = I18n::load_for_session(f.paths(), Some(Vec::new()), Some(preference.clone()));
        let err = catalog.set_language("de").unwrap_err();
        assert!(
            err.starts_with(&format!(
                "could not resolve language preference {}",
                preference.display()
            )),
            "unexpected error for {raw_target}: {err}",
        );
        assert_eq!(
            std::fs::read(f.path("config/dotfiles")).unwrap(),
            b"KEEP_ME"
        );
        assert_eq!(
            std::fs::read(f.path("config/sentinel")).unwrap(),
            b"STAY_PUT"
        );
        assert_eq!(std::fs::read_link(&preference).unwrap(), target);
    }

    let f = Fixture::new();
    f.write("source/i18n/de/flea.json", "{}");
    let preference = f.path("config/flea/language");
    std::fs::create_dir_all(&preference).unwrap();
    let catalog = I18n::load_for_session(f.paths(), Some(Vec::new()), Some(preference.clone()));
    assert_eq!(
        catalog.set_language("de").unwrap_err(),
        format!(
            "language preference {} is not a writable file",
            preference.display()
        ),
    );
    assert!(preference.is_dir());
}

#[test]
fn standalone_saved_language_keeps_bundled_glibc_locale_and_respects_lc_numeric() {
    let f = Fixture::new();
    f.write("source/i18n/ja/flea.json", "{}");
    f.write("source/i18n/de/flea.json", "{}");
    let preference = f.path("config/flea/language");
    f.write("config/flea/language", "ja\n");
    let ja = I18n::load_for_session(
        f.paths(),
        Some(session(&[("LANG", "en_US.UTF-8")])),
        Some(preference.clone()),
    );
    assert_eq!(ja.language(), "ja");
    assert_eq!(ja.locale().glibc_locale, "ja_JP.UTF-8");
    assert_eq!(ja.locale().format_locale, "ja-JP");

    let ja_c_numeric = I18n::load_for_session(
        f.paths(),
        Some(session(&[("LANG", "en_US.UTF-8"), ("LC_NUMERIC", "C")])),
        Some(preference.clone()),
    );
    assert_eq!(ja_c_numeric.language(), "ja");
    assert_eq!(ja_c_numeric.locale().glibc_locale, "ja_JP.UTF-8");
    assert_eq!(ja_c_numeric.locale().format_count(1_234), "1234");

    f.write("config/flea/language", "de\n");
    let de = I18n::load_for_session(
        f.paths(),
        Some(session(&[("LANG", "en_US.UTF-8")])),
        Some(preference),
    );
    assert_eq!(de.language(), "de");
    assert_eq!(de.locale().glibc_locale, "de_DE.UTF-8");
    assert_eq!(de.locale().decimal, ",");
}

#[test]
fn held_text_includes_active_locale_separator_even_when_roster_differs() {
    let f = Fixture::new();
    let mut catalog = I18n::load(f.paths());
    catalog.locale.separator = "\u{2019}".into();
    assert!(
        catalog.held_text().contains('\u{2019}'),
        "held_text must include the active locale's live separator",
    );
}
