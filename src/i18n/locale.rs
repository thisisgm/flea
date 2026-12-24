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
    pub decimal: String,
    pub zero_digit: char,
    pub right_to_left: bool,
    pub(super) separator: String,
    pub(super) grouping: Vec<u8>,
}

impl Default for Locale {
    fn default() -> Self {
        Self {
            code: "en".into(),
            name: "English".into(),
            english_name: "English".into(),
            format_locale: "en-US".into(),
            glibc_locale: "en_US.UTF-8".into(),
            decimal: ".".into(),
            zero_digit: '0',
            right_to_left: false,
            separator: ",".into(),
            grouping: vec![3],
        }
    }
}

// Sample input: "en", "fil" or "pt-BR"; no directory separators are accepted.
pub(super) fn valid_code(code: &str) -> bool {
    let (language, region) = code
        .split_once('-')
        .map_or((code, None), |(a, b)| (a, Some(b)));
    (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && region.is_none_or(|r| r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
}

// Sample input: i18n/rtl-policy.json, whose rtl_languages list is ["ar", "fa", "he", "ur"].
fn right_to_left(code: &str) -> bool {
    static RTL: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let languages = RTL.get_or_init(|| {
        let policy =
            document::parse(include_str!("../../i18n/rtl-policy.json")).unwrap_or(Json::Null);
        policy
            .get("rtl_languages")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .collect()
    });
    let language = code.split('-').next().unwrap_or(code);
    languages.iter().any(|rtl| rtl == language)
}

// The non-ASCII zero digits from Omarchy's roster, checked against the roster fixture.
const NATIVE_ZERO_DIGITS: [(&str, char); 2] = [("bn", '\u{09e6}'), ("fa", '\u{06f0}')];

fn zero_digit(code: &str) -> char {
    NATIVE_ZERO_DIGITS
        .iter()
        .find(|(language, _)| *language == code)
        .map_or('0', |(_, zero)| *zero)
}

/// Build an English-first roster from Flea's installed catalogs and bundled native names.
// Sample input: {"de":{"name":"Deutsch","englishName":"German"}}
pub(super) fn from_catalogs(dirs: &[std::path::PathBuf]) -> Vec<Locale> {
    static NAMES: std::sync::OnceLock<Json> = std::sync::OnceLock::new();
    let names = NAMES.get_or_init(|| {
        document::parse(include_str!("fixtures/locales.json")).unwrap_or(Json::Null)
    });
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
    locales.extend(codes.into_iter().map(|code| {
        let field = |key| {
            names
                .get(&code)
                .and_then(|entry| entry.get(key))
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty())
        };
        let mut locale = Locale {
            name: field("name").unwrap_or(&code).to_owned(),
            english_name: field("englishName").unwrap_or(&code).to_owned(),
            format_locale: field("formatLocale").unwrap_or(&code).to_owned(),
            glibc_locale: field("locale").unwrap_or("C").to_owned(),
            decimal: field("decimal").unwrap_or(".").to_owned(),
            right_to_left: right_to_left(&code),
            zero_digit: zero_digit(&code),
            code,
            ..Locale::default()
        };
        super::format::set_grouping_fallback(&mut locale);
        locale
    }));
    locales
}

// Sample input: "es_ES.UTF-8" or "pt_BR.utf8@euro"; C and POSIX name no language.
fn session_locale(value: &str) -> Option<(String, Option<String>)> {
    let name = value.split(['.', '@']).next()?;
    let (language, region) = name
        .split_once('_')
        .map_or((name, None), |(l, r)| (l, Some(r)));
    let valid =
        (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_lowercase());
    valid.then(|| {
        (
            language.to_owned(),
            region.filter(|r| r.len() == 2).map(str::to_ascii_uppercase),
        )
    })
}

pub(super) const SESSION_KEYS: [&str; 4] = ["LC_ALL", "LC_MESSAGES", "LC_NUMERIC", "LANG"];

// POSIX reads one category from LC_ALL, then the category's own variable, then LANG; empty is unset.
fn category(get: &impl Fn(&str) -> Option<String>, key: &str) -> Option<String> {
    ["LC_ALL", key, "LANG"]
        .iter()
        .find_map(|key| get(key).filter(|value| !value.is_empty()))
}

/// Pick the catalog using LC_ALL, LC_MESSAGES or LANG, and numbers using LC_NUMERIC category precedence.
pub(super) fn pick_from_session(
    roster: &mut [Locale],
    get: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let message = category(&get, "LC_MESSAGES");
    let language = message.as_deref().and_then(session_locale);
    let exact = language.as_ref().and_then(|(language, region)| {
        region.as_ref().map(|region| format!("{language}-{region}"))
    });
    let matching = language.as_ref().and_then(|(language, _)| {
        let regional = format!("{language}-");
        roster
            .iter()
            .position(|l| Some(&l.code) == exact.as_ref())
            .or_else(|| roster.iter().position(|l| l.code == *language))
            .or_else(|| roster.iter().position(|l| l.code.starts_with(&regional)))
            .or_else(|| match language.as_str() {
                "nb" | "nn" => roster.iter().position(|l| l.code == "no"),
                _ => None,
            })
    });
    let at = matching.or_else(|| roster.iter().position(|l| l.code == "en"))?;
    let locale = &mut roster[at];
    if let Some(message) = message {
        locale.glibc_locale = message;
    }
    if let Some(format) = exact.or_else(|| language.map(|(language, _)| language)) {
        locale.format_locale = format;
    }
    let numeric = category(&get, "LC_NUMERIC").or_else(|| category(&get, "LC_MESSAGES"));
    if let Some(numeric) = numeric {
        set_numeric(locale, &numeric);
    } else {
        super::format::set_grouping(locale);
    }
    matching.map(|_| locale.code.clone())
}

/// Apply an explicit session LC_ALL/LC_NUMERIC override to a saved standalone language preference.
pub(super) fn apply_numeric(locale: &mut Locale, get: impl Fn(&str) -> Option<String>) {
    let numeric = ["LC_ALL", "LC_NUMERIC"]
        .iter()
        .find_map(|key| get(key).filter(|value| !value.is_empty()));
    if let Some(numeric) = numeric {
        set_numeric(locale, &numeric);
    }
}

fn set_numeric(locale: &mut Locale, numeric: &str) {
    if let Some(mark) = super::format::decimal_mark(numeric) {
        locale.decimal = mark;
    }
    super::format::set_grouping_from(locale, numeric);
    locale.zero_digit =
        session_locale(numeric).map_or('0', |(language, _)| zero_digit(&language));
}

// Sample input: {"de":{"name":"Deutsch","formatLocale":"de-DE","locale":"de_DE.UTF-8","decimal":","}}.
pub(super) fn parse(text: &str, path: &Path) -> Vec<Locale> {
    let mut locales = Vec::new();
    let document = if text.is_empty() {
        Ok(Json::Null)
    } else {
        document::parse(text)
    };
    if let Err(error) = &document {
        eprintln!("flea: refusing i18n roster {}: {error}", path.display());
    }
    if let Ok(Json::Obj(entries)) = document {
        for (code, entry) in entries {
            if !valid_code(&code) || entry.as_object().is_none() {
                continue;
            }
            let string = |key| {
                entry
                    .get(key)
                    .and_then(Json::as_str)
                    .filter(|s| !s.is_empty())
            };
            let zero_digit = string("zeroDigit")
                .filter(|s| s.chars().count() == 1)
                .and_then(|s| s.chars().next())
                .filter(|c| c.is_numeric() && char::from_u32(*c as u32 + 9).is_some())
                .unwrap_or('0');
            let mut locale = Locale {
                name: string("name").unwrap_or(&code).into(),
                english_name: string("englishName").unwrap_or(&code).into(),
                format_locale: string("formatLocale").unwrap_or("en-US").into(),
                glibc_locale: string("locale").unwrap_or("C").into(),
                decimal: string("decimal").unwrap_or(".").into(),
                zero_digit,
                right_to_left: string("direction") == Some("rtl"),
                code,
                separator: String::new(),
                grouping: Vec::new(),
            };
            super::format::set_grouping_fallback(&mut locale);
            locales.push(locale);
        }
    }
    if !locales.iter().any(|l| l.code == "en") {
        locales.push(Locale::default());
    }
    locales
        .sort_by(|a, b| (a.code != "en", &a.english_name).cmp(&(b.code != "en", &b.english_name)));
    locales
}

#[cfg(test)]
mod session_tests;
