//! The Tailscale page's settings in Flea's own words; the manifest's English labels stay the protocol's.
use super::pages::Row;
use crate::i18n::I18n;

pub(super) fn rows(rows: Vec<Row>, i18n: &I18n) -> Vec<Row> {
    rows.into_iter().map(|row| worded(row, i18n)).collect()
}

fn worded(mut row: Row, i18n: &I18n) -> Row {
    let key = row.id().rsplit(':').next().unwrap_or_default().to_owned();
    match &mut row {
        Row::Check { label, glyph, .. } if key == "showInSidebar" => {
            *label = i18n.tr("plugins.tailnet.show");
            *glyph = "sidebar".into();
        }
        Row::Check { label, glyph, .. } if key == "showOffline" => {
            *label = i18n.tr("plugins.tailnet.show_offline");
            *glyph = "eye".into();
        }
        Row::Choice {
            label,
            glyph,
            labels,
            ..
        } if key == "protocol" => {
            *label = i18n.tr("plugins.tailnet.protocol");
            *glyph = "network".into();
            // SFTP and SMB are names; only the first option is a sentence of Flea's.
            if let Some(auto) = labels.first_mut() {
                *auto = i18n.tr("plugins.tailnet.protocol_auto");
            }
        }
        Row::Field {
            label,
            glyph,
            placeholder,
            ..
        } if key == "username" => {
            *label = i18n.tr("plugins.tailnet.username");
            *glyph = "terminal".into();
            *placeholder = i18n.tr("plugins.tailnet.current_user");
        }
        _ => {}
    }
    row
}

#[cfg(test)]
mod tests {
    use super::super::{builtin, pages, wire::Source};
    use super::*;
    use crate::jsondoc;

    fn page(state: &str) -> Vec<Row> {
        let i18n = crate::i18n::test_catalogs::english();
        let state = jsondoc::parse(state).unwrap();
        let plugin = builtin::plugins(&state)
            .find(|p| p.manifest.id == builtin::TAILSCALE)
            .unwrap();
        assert_eq!(plugin.source, Source::Builtin);
        pages::page_rows(&plugin, &pages::Update::Idle, &i18n)
    }

    #[test]
    fn the_page_draws_every_tailnet_setting_at_its_default() {
        let rows = page("{}");
        assert!(
            matches!(&rows[2], Row::Check { label, glyph, on: true, available: true, .. } if label == "Show Tailnet in sidebar" && glyph == "sidebar")
        );
        assert!(
            matches!(&rows[3], Row::Check { label, glyph, on: false, .. } if label == "Show offline machines" && glyph == "eye")
        );
        assert!(
            matches!(&rows[4], Row::Choice { label, glyph, labels, selected, .. }
            if label == "Default protocol" && glyph == "network" && labels == &["Auto (SFTP / SMB)", "SFTP", "SMB"] && selected == "auto")
        );
        assert!(
            matches!(&rows[5], Row::Field { label, glyph, value, placeholder, .. }
            if label == "SSH username" && glyph == "terminal" && value.is_empty() && placeholder == "Current user")
        );
    }

    #[test]
    fn stored_settings_reach_the_page_and_a_bad_one_falls_back() {
        let rows = page(
            r#"{"plugins":{"flea.tailscale":{"settings":{"showInSidebar":false,"showOffline":"yes","protocol":"nfs","username":"gm"}}}}"#,
        );
        assert!(matches!(&rows[2], Row::Check { on: false, .. }));
        assert!(matches!(&rows[3], Row::Check { on: false, .. }));
        assert!(matches!(&rows[4], Row::Choice { selected, .. } if selected == "auto"));
        assert!(matches!(&rows[5], Row::Field { value, .. } if value == "gm"));
    }
}
