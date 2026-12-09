//! Translations for shared Omarchy references on standalone installs.
use super::document;
use crate::jsondoc::Json;
use std::sync::OnceLock;

pub(super) fn for_locale(code: &str) -> Option<&'static [(String, Json)]> {
    static WORDS: OnceLock<Json> = OnceLock::new();
    WORDS.get_or_init(|| {
        document::parse(include_str!("../../i18n/desktop-words.json"))
            .expect("valid standalone desktop translations")
    }).get(code)?.as_object()
}

pub(super) fn word(code: &str, reference: &str) -> Option<&'static str> {
    for_locale(code)?.iter().find(|(key, _)| key == reference)?.1.as_str()
}
