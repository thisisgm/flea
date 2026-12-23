//! Fixed plugin place refusals emitted by the GUI router and virtual place model.

const REASONS: [(&str, &str); 12] = [
    ("plugin is unavailable", "plugins.place.unavailable"),
    (
        "plugin is unavailable. enable it in settings, plugins",
        "plugins.place.unavailable_enable",
    ),
    (
        "destination already exists",
        "plugins.place.destination_exists",
    ),
    (
        "this operation is unavailable in a plugin place",
        "plugins.place.operation_unavailable",
    ),
    (
        "plugin selection changed. reopen the menu",
        "plugins.place.selection_changed",
    ),
    (
        "delete confirmation expired. review the selection again",
        "plugins.place.delete_expired",
    ),
    (
        "this menu operation is unavailable in a plugin place",
        "plugins.place.menu_unavailable",
    ),
    (
        "copy between different plugin places is unavailable",
        "plugins.place.cross_plugin_copy",
    ),
    ("plugin request queue is full", "plugins.place.busy"),
    ("the plugin is busy. try again", "plugins.place.busy"),
    ("plugin place owner has stopped", "plugins.place.stopped"),
    (
        "the plugin stopped. reopen this place",
        "plugins.place.stopped",
    ),
];

/// The catalog key for a fixed plugin place refusal sentence, compared whole and case folded.
pub fn reason(message: &str) -> Option<&'static str> {
    let text = message.trim().trim_end_matches('.').to_lowercase();
    REASONS
        .iter()
        .find(|(words, _)| *words == text)
        .map(|(_, key)| *key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{I18n, Paths};
    use crate::ui_logic_status_feedback::errors::{passthrough, sentence};
    use std::path::Path;

    fn catalog_in(code: &str) -> I18n {
        let dir = std::env::temp_dir().join(format!(
            "flea-plugin-place-{code}-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let lang = dir.join("language");
        std::fs::write(&lang, format!("{code}\n")).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        I18n::load_for_session(
            Paths {
                omarchy: dir.clone(),
                language_file: lang.clone(),
                catalogs: vec![root.join("i18n")],
            },
            Some(Vec::new()),
            Some(lang),
        )
    }

    #[test]
    fn plugin_place_refusals_translate_in_non_english_catalogs() {
        let english = catalog_in("en");
        let german = catalog_in("de");
        let arabic = catalog_in("ar");
        let messages = [
            "Plugin is unavailable.",
            "Plugin is unavailable. Enable it in Settings, Plugins.",
            "Destination already exists.",
            "This operation is unavailable in a plugin place.",
            "Plugin selection changed. Reopen the menu.",
            "Delete confirmation expired. Review the selection again.",
            "This menu operation is unavailable in a plugin place.",
            "Copy between different plugin places is unavailable.",
            "Plugin request queue is full.",
            "Plugin place owner has stopped.",
        ];
        for message in messages {
            let key = reason(message).unwrap_or_else(|| panic!("unmapped: {message}"));
            let en = passthrough(message).render(&english);
            let de = passthrough(message).render(&german);
            let ar = passthrough(message).render(&arabic);
            assert_eq!(sentence("duplicate", message, "").key, key);
            assert_ne!(de, en, "{message} stayed English in de");
            assert_ne!(ar, en, "{message} stayed English in ar");
            assert_ne!(de, key, "missing de key {key}");
            assert_ne!(ar, key, "missing ar key {key}");
        }
    }

    #[test]
    fn rtl_arrows_point_left_and_bulgarian_png_has_no_em_dash() {
        for code in ["ar", "fa", "he", "ur"] {
            let cat = catalog_in(code);
            assert!(
                cat.tr("jobs.fat.arrow").contains('\u{2190}'),
                "{code}: jobs.fat.arrow must use leftwards arrow",
            );
            assert!(
                cat.tr("preview.link_target").contains('\u{2190}'),
                "{code}: preview.link_target must use leftwards arrow",
            );
        }
        let bg = catalog_in("bg");
        assert!(
            !bg.tr("mime.png").contains('\u{2014}'),
            "bg mime.png must not contain an em dash",
        );
    }
}
