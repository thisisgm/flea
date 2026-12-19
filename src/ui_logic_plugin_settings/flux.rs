//! The Flux settings page draws facts from the local CLI rather than writing plugin settings.
use super::{pages::Row, wire::Plugin};
use crate::i18n::I18n;
use crate::ui_logic_send_share::{flux, share};

pub const SERVICE_ID: &str = "flux.service";
pub const FOLDER_ID: &str = "flux.folder";
pub const DISCOVER_ID: &str = "flux.discover";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Refresh,
    On,
    Off,
    Discover,
}

impl Command {
    pub fn args(self) -> Option<&'static str> {
        match self {
            Self::Refresh => None,
            Self::On => Some("on"),
            Self::Off => Some("off"),
            Self::Discover => Some("discover"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub installed: bool,
    pub busy: bool,
    pub status: Option<flux::Status>,
    pub folder: String,
    pub failed: bool,
}

fn summary(page: &Page, i18n: &I18n) -> String {
    if page.busy {
        return i18n.tr("send.providers.flux_checking");
    }
    if !page.installed {
        return i18n.tr("plugins.flux.install");
    }
    let Some(status) = &page.status else {
        return i18n.tr("send.providers.flux_status_failed");
    };
    if !status.running() {
        return i18n.tr(share::flux_status_key(&status.code));
    }
    let online = status
        .peers
        .iter()
        .filter(|peer| peer.online)
        .count()
        .to_string();
    let paired = status.peers.len().to_string();
    i18n.tr_args("plugins.flux.devices", &[&online, &paired])
}

pub(super) fn rows(plugin: &Plugin, page: &Page, i18n: &I18n) -> Vec<Row> {
    let running = page.status.as_ref().is_some_and(flux::Status::running);
    let available = plugin.enabled && plugin.failure.is_none() && page.installed && !page.busy;
    let mut rows = vec![
        Row::Choice {
            id: SERVICE_ID.into(),
            label: i18n.tr("plugins.flux.service"),
            glyph: "flux".into(),
            values: vec!["off".into(), "on".into()],
            labels: vec![i18n.tr("plugins.flux.off"), i18n.tr("plugins.flux.on")],
            swatches: Vec::new(),
            selected: if running { "on" } else { "off" }.into(),
            available,
        },
        Row::Hint {
            text: i18n.tr("plugins.flux.service_hint"),
        },
        Row::Action {
            id: FOLDER_ID.into(),
            label: i18n.tr("plugins.flux.open_folder"),
            glyph: "download".into(),
            value: flux::clean(&crate::bytename::display(&page.folder)),
            chevron: available && !page.folder.is_empty(),
            available: available && !page.folder.is_empty(),
        },
        Row::Action {
            id: DISCOVER_ID.into(),
            label: i18n.tr("plugins.flux.discover"),
            glyph: "flux".into(),
            value: String::new(),
            chevron: available && running,
            available: available && running,
        },
        Row::Fact {
            text: i18n.tr("plugins.flux.status"),
            value: summary(page, i18n),
        },
    ];
    if page.failed {
        rows.push(Row::Hint {
            text: i18n.tr("plugins.flux.command_failed"),
        });
    }
    rows
}
