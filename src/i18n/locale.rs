use super::document;
use crate::jsondoc::Json;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locale {
    pub code: String,
    pub name: String,
    pub english_name: String,
    pub format_locale: String,
    /// POSIX message locale, also used by the GUI to choose regional glyphs.
    pub glibc_locale: String,
    pub(super) time_locale: Option<String>,
    pub decimal: String,
    pub zero_digit: char,
    pub right_to_left: bool,
    pub(super) separator: String,
    pub(super) grouping: Vec<u8>,
}

impl Default for Locale {
    fn default() -> Self {
        Self {
            code: "en".into(), name: "English".into(), english_name: "English".into(),
            format_locale: "en-US".into(), glibc_locale: "en_US.UTF-8".into(),
            time_locale: None, decimal: ".".into(), zero_digit: '0', right_to_left: false,
            separator: ",".into(), grouping: vec![3],
        }
    }
}

// Sample input: "en", "fil" or "pt-BR"; no directory separators are accepted.
pub(super) fn valid_code(code: &str) -> bool {
    let (language, region) = code.split_once('-').map_or((code, None), |(a, b)| (a, Some(b)));
    (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
}

// Sample input: i18n/rtl-policy.json, whose rtl_languages list is ["ar", "fa", "he", "ur"].
fn right_to_left(code: &str) -> bool {
    static RTL: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let languages = RTL.get_or_init(|| {
        let policy = document::parse(include_str!("../../i18n/rtl-policy.json")).unwrap_or(Json::Null);
        policy.get("rtl_languages").and_then(Json::as_array).unwrap_or_default()
            .iter().filter_map(Json::as_str).map(str::to_owned).collect()
    });
    let language = code.split('-').next().unwrap_or(code);
    languages.iter().any(|rtl| rtl == language)
}

// The zero digits other than '0' that Omarchy's locales.json gives a language
// (src/i18n/fixtures/locales.json holds a copy, and a test keeps the two in step).
const NATIVE_ZERO_DIGITS: [(&str, char); 2] = [("bn", '\u{09e6}'), ("fa", '\u{06f0}')];

fn zero_digit(code: &str) -> char {
    NATIVE_ZERO_DIGITS.iter().find(|(language, _)| *language == code).map_or('0', |(_, zero)| *zero)
}

/// Without Omarchy's roster: one locale per catalog Flea ships, English first, so the session's
/// language can still choose one. Names stay the codes, since only Omarchy's roster carries them;
/// the direction comes from i18n/rtl-policy.json, the list Omarchy's roster agrees with.
pub(super) fn from_catalogs(dirs: &[std::path::PathBuf]) -> Vec<Locale> {
    let mut codes: Vec<String> = dirs
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter(|entry| entry.path().join("flea.json").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|code| valid_code(code) && code != "en")
        .collect();
    codes.sort();
    codes.dedup();
    let mut locales = vec![Locale::default()];
    locales.extend(codes.into_iter().map(|code| Locale {
        name: code.clone(),
        english_name: code.clone(),
        format_locale: code.clone(),
        glibc_locale: "C".into(),
        right_to_left: right_to_left(&code),
        zero_digit: zero_digit(&code),
        code,
        ..Locale::default()
    }));
    locales
}

// Sample input: "es_ES.UTF-8" or "pt_BR.utf8@euro"; C and POSIX name no language.
fn session_locale(value: &str) -> Option<(String, Option<String>)> {
    let name = value.split(['.', '@']).next()?;
    let (language, region) = name.split_once('_').map_or((name, None), |(l, r)| (l, Some(r)));
    let valid = (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    valid.then(|| (language.to_owned(), region.filter(|r| r.len() == 2).map(str::to_ascii_uppercase)))
}

/// The roster entry the session's own locale picks, LC_ALL over LC_MESSAGES over LANG as gettext
/// reads them: the exact region, then the bare language, then any region of that language. Numbers
/// and dates then follow the session's LC_NUMERIC and LC_TIME, since those are the user's choice.
pub(super) const SESSION_KEYS: [&str; 5] = ["LC_ALL", "LC_MESSAGES", "LC_NUMERIC", "LC_TIME", "LANG"];

// POSIX reads one category from LC_ALL, then the category's own variable, then LANG; empty is unset.
fn category(get: &impl Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    ["LC_ALL", key, "LANG"].iter().find_map(|key| get(key).filter(|value| !value.is_empty()))
}

pub(super) fn pick_from_session(roster: &mut [Locale], get: impl Fn(&str) -> Option<String>) -> Option<String> {
    let message = category(&get, "LC_MESSAGES");
    let language = message.as_deref().and_then(session_locale);
    let exact = language.as_ref().and_then(|(language, region)| {
        region.as_ref().map(|region| format!("{language}-{region}"))
    });
    let matching = language.as_ref().and_then(|(language, _)| {
        let regional = format!("{language}-");
        roster.iter().position(|l| Some(&l.code) == exact.as_ref())
            .or_else(|| roster.iter().position(|l| l.code == *language))
            .or_else(|| roster.iter().position(|l| l.code.starts_with(&regional)))
    });
    let at = matching.or_else(|| roster.iter().position(|l| l.code == "en"))?;
    let locale = &mut roster[at];
    if let Some(message) = message {
        locale.glibc_locale = message;
    }
    locale.time_locale = category(&get, "LC_TIME");
    if let Some(format) = exact.or_else(|| language.map(|(language, _)| language)) {
        locale.format_locale = format;
    }
    let numeric = category(&get, "LC_NUMERIC").or_else(|| category(&get, "LC_MESSAGES"));
    if let Some(numeric) = numeric {
        if let Some(mark) = super::format::decimal_mark(&numeric) {
            locale.decimal = mark;
        }
        super::format::set_grouping_from(locale, &numeric);
    }
    matching.map(|_| locale.code.clone())
}

// Sample input: {"de":{"name":"Deutsch","formatLocale":"de-DE","locale":"de_DE.UTF-8","decimal":","}}.
pub(super) fn parse(text: &str, path: &Path) -> Vec<Locale> {
    let mut locales = Vec::new();
    let document = if text.is_empty() { Ok(Json::Null) } else { document::parse(text) };
    if let Err(error) = &document {
        eprintln!("flea: refusing i18n roster {}: {error}", path.display());
    }
    if let Ok(Json::Obj(entries)) = document {
        for (code, entry) in entries {
            if !valid_code(&code) || entry.as_object().is_none() {
                continue;
            }
            let string = |key| entry.get(key).and_then(Json::as_str).filter(|s| !s.is_empty());
            let zero_digit = string("zeroDigit").filter(|s| s.chars().count() == 1)
                .and_then(|s| s.chars().next())
                .filter(|c| c.is_numeric() && char::from_u32(*c as u32 + 9).is_some())
                .unwrap_or('0');
            let mut locale = Locale {
                name: string("name").unwrap_or(&code).into(),
                english_name: string("englishName").unwrap_or(&code).into(),
                format_locale: string("formatLocale").unwrap_or("en-US").into(),
                glibc_locale: string("locale").unwrap_or("C").into(),
                time_locale: None, decimal: string("decimal").unwrap_or(".").into(), zero_digit,
                right_to_left: string("direction") == Some("rtl"), code,
                separator: String::new(), grouping: Vec::new(),
            };
            super::format::set_grouping(&mut locale);
            locales.push(locale);
        }
    }
    if !locales.iter().any(|l| l.code == "en") {
        locales.push(Locale::default());
    }
    locales.sort_by(|a, b| (a.code != "en", &a.english_name).cmp(&(b.code != "en", &b.english_name)));
    locales
}

#[cfg(test)]
mod session_tests {
    use super::{pick_from_session, Locale};

    fn roster(codes: &[&str]) -> Vec<Locale> {
        codes.iter().map(|code| Locale { code: (*code).into(), ..Locale::default() }).collect()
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
    fn numbers_and_dates_follow_their_own_category_over_lang() {
        let pairs = [("LC_NUMERIC", "en_US.UTF-8"), ("LC_TIME", ""), ("LANG", "de_DE.UTF-8")];
        assert_eq!(super::category(&env(&pairs), "LC_NUMERIC").as_deref(), Some("en_US.UTF-8"));
        assert_eq!(super::category(&env(&pairs), "LC_TIME").as_deref(), Some("de_DE.UTF-8"));
        let all = [("LC_ALL", "fr_FR.UTF-8"), ("LC_NUMERIC", "en_US.UTF-8"), ("LANG", "de_DE.UTF-8")];
        assert_eq!(super::category(&env(&all), "LC_NUMERIC").as_deref(), Some("fr_FR.UTF-8"));
        assert_eq!(super::category(&env(&[("LC_MESSAGES", "de_DE.UTF-8")]), "LC_NUMERIC"), None);
        // C is generated on every machine, so the mixed session is checked end to end with it.
        let mut list = roster(&["en", "de"]);
        list[1].decimal = ",".into();
        let mixed = [("LANG", "de_DE.UTF-8"), ("LC_NUMERIC", "C"), ("LC_TIME", "C")];
        assert_eq!(pick_from_session(&mut list, env(&mixed)).as_deref(), Some("de"));
        assert_eq!((list[1].decimal.as_str(), list[1].separator.as_str()), (".", ""));
        assert_eq!(list[1].format_size(22_100), "22.1 kB");
        assert_eq!(list[1].glibc_locale, "de_DE.UTF-8");
        assert_eq!(list[1].time_locale.as_deref(), Some("C"));
        assert_eq!(list[1].format_locale, "de-DE");
        // Without a numeric variable of its own, the message language's locale formats numbers too.
        let mut list = roster(&["en", "de"]);
        assert_eq!(pick_from_session(&mut list, env(&[("LC_MESSAGES", "de_DE.UTF-8")])).as_deref(), Some("de"));
        assert_eq!(list[1].glibc_locale, "de_DE.UTF-8");
    }

    #[test]
    fn catalog_locales_take_their_direction_from_the_rtl_policy() {
        assert!(super::right_to_left("ar") && super::right_to_left("he") && super::right_to_left("fa"));
        assert!(super::right_to_left("ur"));
        assert!(!super::right_to_left("es-MX") && !super::right_to_left("en"));
    }

    #[test]
    fn catalog_zero_digits_match_omarchys_roster_for_every_shipped_catalog() {
        let roster = super::parse(include_str!("fixtures/locales.json"), std::path::Path::new("fixture"));
        let catalogs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("i18n");
        for locale in super::from_catalogs(&[catalogs]) {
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
}
