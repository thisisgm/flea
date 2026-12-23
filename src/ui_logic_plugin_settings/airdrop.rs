//! The AirDrop plugin's page (board 0401-airdrop-page): Receiving, where received files go, and what this computer can do.
use super::pages::Row;
use super::wire::Plugin;
use crate::i18n::I18n;
use crate::ui_logic_send_share::airdrop::{adapter_value, Adapter, Readiness};

pub const RECEIVING_ID: &str = "airdrop.receiving";
pub const FOLDER_ID: &str = "airdrop.folder";
pub const RECEIVING: [&str; 3] = ["off", "everyone", "contacts"];

// What the window knows that the plugin listing does not: the radio, the folder in effect and the CLI's adapter report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub receiving: bool,
    pub audience: &'static str,
    pub folder: String,
    pub shown_as: String,
    pub adapter: Adapter,
}

// The folder the page saved, when it names one.
pub fn saved_folder(plugin: &Plugin) -> Option<String> {
    plugin
        .settings
        .iter()
        .find_map(|(key, value)| match (key.as_str(), value) {
            ("folder", super::schema::Value::Text(path)) if path.starts_with('/') => {
                Some(path.clone())
            }
            _ => None,
        })
}

// The folder's own name in the value column, as the board's "Downloads".
fn leaf(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
        .to_string()
}

pub fn rows(plugin: &Plugin, page: &Page, i18n: &I18n) -> Vec<Row> {
    let on = plugin.enabled;
    let available = on && (page.adapter.ready() || page.receiving);
    // Nothing asks the adapter while AirDrop is off, so an unasked one says so rather than Checking.
    let adapter = if !on && page.adapter.readiness == Readiness::Checking {
        i18n.tr("send.rclone.not_checked")
    } else {
        adapter_value(&page.adapter, i18n)
    };
    let labels = [
        i18n.tr("plugins.airdrop.receiving.off"),
        i18n.tr("plugins.airdrop.receiving.everyone"),
        i18n.tr("plugins.airdrop.receiving.contacts"),
    ]
    .into();
    vec![
        Row::Group {
            id: format!("{}:enabled", plugin.manifest.id),
            label: super::pages::name(plugin, i18n),
            switch: Some(on),
            action: None,
        },
        Row::Choice {
            id: RECEIVING_ID.into(),
            label: i18n.tr("plugins.airdrop.receiving"),
            glyph: "airdrop".into(),
            values: RECEIVING.iter().map(|v| v.to_string()).collect(),
            labels,
            swatches: Vec::new(),
            selected: if page.receiving && page.audience == "contacts" {
                "contacts"
            } else if page.receiving {
                "everyone"
            } else {
                "off"
            }
            .into(),
            available,
        },
        Row::Action {
            id: FOLDER_ID.into(),
            label: i18n.tr("plugins.airdrop.folder"),
            glyph: "download".into(),
            value: leaf(&page.folder),
            chevron: available,
            available,
        },
        Row::Group {
            id: "airdrop.computer".into(),
            label: i18n.tr("plugins.airdrop.computer"),
            switch: None,
            action: None,
        },
        Row::Fact {
            text: i18n.tr("plugins.airdrop.shown_as"),
            value: page.shown_as.clone(),
        },
        Row::Fact {
            text: i18n.tr("plugins.airdrop.adapter"),
            value: adapter,
        },
    ]
}

// The stack the plugin builds on, named on its page (proposal board 0401-airdrop-credit).
pub fn credit_rows(i18n: &I18n) -> Vec<Row> {
    vec![
        Row::Group {
            id: "airdrop.credits".into(),
            label: i18n.tr("plugins.airdrop.credits"),
            switch: None,
            action: None,
        },
        Row::Fact {
            text: i18n.tr_args("plugins.airdrop.credit", &["owly", "Tristan (@t4t5)"]),
            value: "MIT".into(),
        },
        Row::Fact {
            text: i18n.tr_args(
                "plugins.airdrop.credit",
                &["Omdrop", "Brent Kearney (@netmojo)"],
            ),
            value: "MIT".into(),
        },
    ]
}

#[cfg(test)]
#[path = "airdrop_tests.rs"]
mod tests;
