//! Translated labels cached when the language changes, outside paint.
use crate::g2::status_feedback::caption::{heading_for, tracking_for};
use flea::i18n::I18n;
use flea::ui_logic_network_shares::form::PROTOCOLS;

pub struct Words {
    pub show_password: String,
    pub tracking: f32,
    pub title: String,
    pub retry_title: String,
    pub failed_title: String,
    pub escape: String,
    pub protocols: [String; 5],
    pub fields: [String; 7],
    pub path: String,
    pub export: String,
    pub host_hint: String,
    pub password_hint: String,
    pub remember: String,
    pub remember_hint: String,
    pub nfs_hint: String,
    pub mounts_as: String,
    pub discover: String,
    pub cancel: String,
    pub connect: String,
    pub retry: String,
    pub connecting: String,
    pub saving: String,
    pub close: String,
    pub tls: String,
}

impl Words {
    pub fn new(catalog: &I18n) -> Self {
        let tr = |key| catalog.tr(key);
        let heading = |key| heading_for(&tr(key), catalog.language());
        Self {
            show_password: catalog.tr("card.show_password"),
            tracking: tracking_for(catalog.language()),
            title: tr("network.title"),
            retry_title: tr("network.retry_title"),
            failed_title: tr("network.failed_title"),
            escape: tr("network.escape"),
            protocols: PROTOCOLS.map(|p| tr(p.key())),
            fields: [
                "network.label",
                "network.host",
                "network.port",
                "network.share",
                "network.domain",
                "network.username",
                "network.password",
            ]
            .map(heading),
            path: heading("network.path"),
            export: heading("network.export"),
            host_hint: tr("network.host_hint"),
            password_hint: tr("network.password_hint"),
            remember: tr("network.remember_password"),
            remember_hint: tr("network.remember_hint"),
            nfs_hint: tr("network.nfs_hint"),
            mounts_as: tr("network.mounts_as"),
            discover: tr("network.discover_nearby"),
            cancel: tr("network.cancel"),
            connect: tr("network.connect"),
            retry: tr("network.retry"),
            connecting: tr("network.connecting"),
            saving: tr("network.saving"),
            close: tr("network.close"),
            tls: tr("network.tls"),
        }
    }
}
