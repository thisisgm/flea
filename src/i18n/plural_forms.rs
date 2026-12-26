//! Snapshot of one plural key's resolved CLDR forms so row painting formats counts without holding I18n.
use super::{catalog, plural, substitute, I18n, Locale};
use crate::jsondoc::Json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluralForms {
    language: String,
    zero: Option<String>,
    one: Option<String>,
    two: Option<String>,
    few: Option<String>,
    many: Option<String>,
    other: String,
}

impl Default for PluralForms {
    fn default() -> Self {
        Self {
            language: "en".into(),
            zero: None,
            one: Some("%1 item".into()),
            two: None,
            few: None,
            many: None,
            other: "%1 items".into(),
        }
    }
}

impl PluralForms {
    pub fn format(&self, locale: &Locale, count: u64) -> String {
        let clamped = count.min(i64::MAX as u64) as i64;
        let form = plural::category(&self.language, clamped);
        let template = match form {
            "zero" => self.zero.as_deref(),
            "one" => self.one.as_deref(),
            "two" => self.two.as_deref(),
            "few" => self.few.as_deref(),
            "many" => self.many.as_deref(),
            _ => None,
        }
        .unwrap_or(&self.other);
        let number = locale.format_count(clamped);
        substitute(template, &[number.as_str()])
    }

    /// Representative strings across every present plural form up to five-digit counts, for sizing item-count cells.
    pub fn samples(&self, locale: &Locale) -> Vec<String> {
        let one = if plural::category(&self.language, 99_991) == "one" { 99_991 } else { 1 };
        let two = if plural::category(&self.language, 99_992) == "two" { 99_992 } else { 2 };
        [
            (self.zero.as_deref(), 0_i64),
            (self.one.as_deref(), one),
            (self.two.as_deref(), two),
            (self.few.as_deref(), 99_999),
            (self.many.as_deref(), 99_999),
            (Some(self.other.as_str()), 99_999),
        ]
        .into_iter()
        .filter_map(|(template, count)| {
            let number = locale.format_count(count);
            Some(substitute(template?, &[number.as_str()]))
        })
        .collect()
    }
}

impl I18n {
    pub fn plural_forms(&self, key: &str) -> PluralForms {
        let Some(source) = self
            .english
            .get(key)
            .or_else(|| self.builtin_english.get(key))
        else {
            return PluralForms {
                language: "en".into(),
                zero: None,
                one: None,
                two: None,
                few: None,
                many: None,
                other: key.into(),
            };
        };
        let translated = self.translated.get(key).filter(|value| {
            matches!(
                (source, *value),
                (Json::Str(_), Json::Str(_)) | (Json::Obj(_), Json::Obj(_))
            )
        });
        let active = translated.filter(|value| catalog::pick_form(value, "other").is_some());
        let (language, table) = match active {
            Some(value) => (self.language().to_owned(), value),
            None => ("en".to_owned(), source),
        };
        let resolve = |cat: &str| {
            catalog::pick_form(table, cat)
                .or_else(|| catalog::pick_form(source, cat))
                .map(|line| self.paragraph(line, line.into()))
        };
        let other = resolve("other").unwrap_or_else(|| key.into());
        PluralForms {
            language,
            zero: resolve("zero"),
            one: resolve("one"),
            two: resolve("two"),
            few: resolve("few"),
            many: resolve("many"),
            other,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::backend::testdir::TestDir;
    use crate::i18n::{I18n, Paths};

    #[test]
    fn plural_forms_match_trn_across_all_shipped_locales() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("i18n");
        let fixtures =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/i18n/fixtures");
        let tmp = TestDir::new("plural-forms-50");
        let lang_file = tmp.path().join("language");
        let omarchy = tmp.path().join("omarchy");
        let i18n_dir = omarchy.join("default/i18n");
        std::fs::create_dir_all(&i18n_dir).unwrap();
        std::fs::copy(fixtures.join("locales.json"), i18n_dir.join("locales.json")).unwrap();
        let counts: &[u64] = &[
            0, 1, 2, 3, 4, 5, 10, 11, 12, 19, 20, 21, 22, 25, 100, 101, 102, 1000, 1_000_000,
        ];
        let mut checked = 0;
        for entry in std::fs::read_dir(&root).unwrap() {
            let entry = entry.unwrap();
            if !entry.path().join("flea.json").is_file() {
                continue;
            }
            let code = entry.file_name().to_string_lossy().into_owned();
            std::fs::write(
                &lang_file,
                format!(
                    "{code}
"
                ),
            )
            .unwrap();
            let mut i18n = I18n::load(Paths {
                catalogs: vec![root.clone()],
                omarchy: omarchy.clone(),
                language_file: lang_file.clone(),
            });
            i18n.mark_paragraphs();
            assert_eq!(i18n.language(), code);
            let forms = i18n.plural_forms("items.count");
            for &count in counts {
                assert_eq!(
                    forms.format(i18n.locale(), count),
                    i18n.trn("items.count", count as i64),
                    "locale {code} count {count}"
                );
            }
            checked += 1;
        }
        assert_eq!(checked, 50);
    }
}
