use super::{pick_from_session, Locale};

fn roster(codes: &[&str]) -> Vec<Locale> {
    codes.iter().map(|code| Locale {
        code: (*code).into(), zero_digit: super::zero_digit(code), ..Locale::default()
    }).collect()
}

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| (*v).to_owned())
}

#[test]
fn the_exact_region_then_the_language_then_any_region() {
    let mut list = roster(&["en", "es-MX", "pt", "pt-BR"]);
    assert_eq!(pick_from_session(&mut list, env(&[("LANG", "es_ES.UTF-8")])).as_deref(), Some("es-MX"));
    assert_eq!(list[1].glibc_locale, "es_ES.UTF-8");
    assert_eq!(list[1].format_locale, "es-ES");
    assert_eq!(pick_from_session(&mut list, env(&[("LANG", "pt_BR.UTF-8")])).as_deref(), Some("pt-BR"));
    assert_eq!(pick_from_session(&mut list, env(&[("LANG", "pt_PT.UTF-8")])).as_deref(), Some("pt"));
}

#[test]
fn numbers_follow_their_own_category_over_lang() {
    let pairs = [("LC_NUMERIC", "en_US.UTF-8"), ("LANG", "de_DE.UTF-8")];
    assert_eq!(super::category(&env(&pairs), "LC_NUMERIC").as_deref(), Some("en_US.UTF-8"));
    let all = [("LC_ALL", "fr_FR.UTF-8"), ("LC_NUMERIC", "en_US.UTF-8"), ("LANG", "de_DE.UTF-8")];
    assert_eq!(super::category(&env(&all), "LC_NUMERIC").as_deref(), Some("fr_FR.UTF-8"));
    assert_eq!(super::category(&env(&[("LC_MESSAGES", "de_DE.UTF-8")]), "LC_NUMERIC"), None);
    // C is generated on every machine, so the mixed session is checked end to end with it.
    let mut list = roster(&["en", "de"]);
    list[1].decimal = ",".into();
    let mixed = [("LANG", "de_DE.UTF-8"), ("LC_NUMERIC", "C")];
    assert_eq!(pick_from_session(&mut list, env(&mixed)).as_deref(), Some("de"));
    assert_eq!((list[1].decimal.as_str(), list[1].separator.as_str()), (".", ""));
    assert_eq!(list[1].format_size(22_100), "22.1 kB");
    assert_eq!(list[1].glibc_locale, "de_DE.UTF-8");
    assert_eq!(list[1].format_locale, "de-DE");
}

#[test]
fn session_zero_digit_uses_ascii_for_c_and_english_numeric_locales() {
    for numeric in ["C", "en_US.UTF-8"] {
        let mut list = roster(&["en", "fa"]);
        let pairs = [("LC_MESSAGES", "fa_IR.UTF-8"), ("LC_NUMERIC", numeric)];
        assert_eq!(pick_from_session(&mut list, env(&pairs)).as_deref(), Some("fa"));
        let locale = &list[1];
        assert_eq!((locale.zero_digit, locale.format_size(22_100).as_str()), ('0', "22.1 kB"), "{numeric}");
    }
}

#[test]
fn session_zero_digit_uses_persian_digits_with_english_messages() {
    let mut list = roster(&["en", "fa"]);
    let pairs = [("LC_MESSAGES", "en_US.UTF-8"), ("LC_NUMERIC", "fa_IR.UTF-8")];
    assert_eq!(pick_from_session(&mut list, env(&pairs)).as_deref(), Some("en"));
    assert_eq!(list[0].zero_digit, '\u{06f0}');
}

#[test]
fn session_zero_digit_falls_back_to_lang_or_messages() {
    for key in ["LANG", "LC_MESSAGES"] {
        let mut list = roster(&["en", "fa"]);
        list[1].zero_digit = '0';
        assert_eq!(pick_from_session(&mut list, env(&[(key, "fa_IR.UTF-8")])).as_deref(), Some("fa"));
        assert_eq!(list[1].zero_digit, '\u{06f0}', "{key}");
    }
}

#[test]
fn catalog_locales_take_their_direction_from_the_rtl_policy() {
    assert!(super::right_to_left("ar") && super::right_to_left("he") && super::right_to_left("fa"));
    assert!(super::right_to_left("ur"));
    assert!(!super::right_to_left("es-MX") && !super::right_to_left("en"));
}

#[test]
fn catalog_zero_digits_match_omarchys_roster_for_every_shipped_catalog() {
    let roster = super::parse(include_str!("../fixtures/locales.json"), std::path::Path::new("fixture"));
    let catalogs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
    let standalone = super::from_catalogs(&[catalogs]);
    for code in ["bn", "fa"] {
        assert!(standalone.iter().any(|l| l.code == code), "{code}");
    }
    for locale in standalone {
        let omarchy = roster.iter().find(|l| l.code == locale.code).map_or('0', |l| l.zero_digit);
        assert_eq!(locale.zero_digit, omarchy, "{}", locale.code);
    }
}

#[test]
fn lc_all_wins_and_c_or_an_unknown_language_picks_nothing() {
    let mut list = roster(&["en", "de", "fr"]);
    let pairs = [("LC_ALL", "fr_FR.UTF-8"), ("LC_MESSAGES", "de_DE.UTF-8"), ("LANG", "en_US.UTF-8")];
    assert_eq!(pick_from_session(&mut list, env(&pairs)).as_deref(), Some("fr"));
    assert_eq!(pick_from_session(&mut list, env(&[("LANG", "C.UTF-8")])), None);
    assert_eq!(pick_from_session(&mut list, env(&[("LANG", "ja_JP.UTF-8")])), None);
    assert_eq!(pick_from_session(&mut list, env(&[])), None);
}
