//! Quick Look facts assembled from a held row and its already loaded preview.
use crate::i18n::I18n;

pub struct Fact {
    pub label: String,
    pub value: String,
    pub number: bool,
}

#[derive(Clone, Debug)]
pub struct Info {
    pub size: u64,
    pub modified: i64,
    pub kind: String,
}

impl From<&crate::protocol::RowFacts> for Info {
    fn from(row: &crate::protocol::RowFacts) -> Self {
        Self { size: row.size, modified: row.mtime, kind: row.kind.clone() }
    }
}

impl Info {
    pub fn facts(&self, catalog: &I18n, detail: Option<(&str, String)>) -> Vec<Fact> {
        let locale = catalog.locale();
        let mut facts = vec![Fact {
            label: catalog.tr("preview.fact.size"),
            value: locale.format_size(self.size),
            number: true,
        }];
        if let Some(value) = (self.modified != 0).then(|| locale.format_date(self.modified)).flatten() {
            facts.push(Fact { label: catalog.tr("preview.fact.modified"), value, number: true });
        }
        if let Some((key, value)) = detail.or_else(|| {
            (!self.kind.is_empty()).then(|| ("preview.fact.kind", self.kind.clone()))
        }) {
            facts.push(Fact { label: catalog.tr(key), value, number: key != "preview.fact.kind" });
        }
        facts
    }
}

pub fn pixels(catalog: &I18n, width: i64, height: i64) -> Option<(&'static str, String)> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let locale = catalog.locale();
    Some((
        "preview.fact.pixels",
        catalog.tr_args("preview.pixels", &[&locale.format_count(width), &locale.format_count(height)]),
    ))
}

pub fn duration(catalog: &I18n, ms: i64) -> (&'static str, String) {
    let clock = crate::ui_logic_media_preview::duration(ms);
    let value = clock.split(':').map(|part| catalog.locale().localize_number(part)).collect::<Vec<_>>().join(":");
    ("preview.fact.duration", value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quick_look_info_uses_available_facts() {
        let catalog = crate::ui_logic_preview_core::english();
        let info = Info { size: 0, modified: 1_700_000_000, kind: "PNG image".into() };
        let facts = info.facts(&catalog, pixels(&catalog, 640, 480));
        assert_eq!(facts.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(), ["Size", "Modified", "Pixels"]);
        assert_eq!(facts[0].value, "0 B");
        assert_eq!(Some(&facts[1].value), catalog.locale().format_date(info.modified).as_ref());
        assert_eq!(facts[2].value, "640 × 480");
        let missing_date = Info { modified: 0, ..info };
        let facts = missing_date.facts(&catalog, pixels(&catalog, 640, 0));
        assert_eq!(facts[1].value, "PNG image");
        assert_eq!(facts.len(), 2);
    }
}
