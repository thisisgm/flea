//! Shared frontend bindings for the bundled AirDrop CLI.
use crate::i18n::I18n;
use crate::jsondoc::{self, Json};

#[path = "airdrop_cli.rs"]
mod cli;
pub use cli::*;

pub use super::airdrop_browse::{browse_line, is_peer, Peer};

pub const PROGRAM: &str = "flea-airdrop";
pub const TIMEOUT_EXPIRED: i32 = 124;
pub const RADIO_EXPIRED: &str = r#"{"event":"radio_state","state":"idle","reason":"expired"}"#;
// Everyone for 10 Minutes, Apple's own words, is how long one turn-on holds the radio.
pub const WINDOW_SECS: u64 = 600;
// One flyout open browses this long; a receiver answers within a few seconds of its first advert.
pub const BROWSE_SECS: u64 = 30;
pub const DOCTOR_TIMEOUT_SECS: u64 = 10;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Readiness {
    #[default]
    Checking,
    // The bundled CLI could not be found.
    Missing,
    Ready,
    // No card AirDrop can drive.
    NoCard,
    // AirDrop's table marks this card as known not to work.
    Broken,
    // A card AirDrop has not tested, which runs only once allowed.
    Untested,
    // The radio service is unavailable.
    NoService,
    // Anything else in the way, such as an access point on the wrong channel.
    NotReady,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Adapter {
    pub readiness: Readiness,
    // The card's name for the page: "Intel AX210", else its driver.
    pub card: String,
}

impl Adapter {
    pub fn ready(&self) -> bool {
        self.readiness == Readiness::Ready
    }
}

// Card names for the PCI and USB ids AirDrop's hardware table lists (AirDrop README, 2026-11-03).
const CARDS: [(&str, &str); 30] = [
    ("8086:2725", "Intel AX210"),
    ("8086:2723", "Intel AX200"),
    ("8086:02f0", "Intel AX201"),
    ("8086:51f0", "Intel AX211"),
    ("8086:51f1", "Intel AX211"),
    ("8086:7a70", "Intel AX211"),
    ("8086:7740", "Intel AX211"),
    ("8086:2526", "Intel 9260"),
    ("8086:a370", "Intel 9560"),
    ("8086:272b", "Intel BE200"),
    ("8086:e440", "Intel BE"),
    ("8086:24fd", "Intel 8265"),
    ("8086:24f3", "Intel 8260"),
    ("8086:095a", "Intel 7265"),
    ("14c3:0717", "MediaTek MT7925"),
    ("14c3:7961", "MediaTek MT7921"),
    ("14c3:0616", "MediaTek MT7922"),
    ("14c3:7927", "MediaTek MT7927"),
    ("0e8d:7612", "MediaTek MT7612U"),
    ("10ec:b822", "Realtek RTL8822BE"),
    ("10ec:b851", "Realtek RTL8851BE"),
    ("10ec:8852", "Realtek RTL8852AE"),
    ("10ec:b852", "Realtek RTL8852BE"),
    ("10ec:c852", "Realtek RTL8852CE"),
    ("10ec:8922", "Realtek RTL8922AE"),
    ("35bc:0108", "Realtek RTL8852BU"),
    ("10ec:c821", "Realtek RTL8821CE"),
    ("2357:0120", "Realtek RTL8821AU"),
    ("168c:002e", "Atheros AR9287"),
    ("17cb:1103", "Qualcomm WCN6855"),
];

pub(super) fn field<'a>(doc: &'a Json, key: &str) -> &'a str {
    doc.get(key).and_then(Json::as_str).unwrap_or_default()
}

// Sample input: {"station":"wlp2s0","driver":"iwlwifi","device":"8086:24fd","status":"tested","hardware":true,"missing":[{"id":"backend","say":"..."}]}
pub fn doctor(stdout: &str, exit_code: i32) -> Adapter {
    let Ok(doc) = jsondoc::parse(stdout.trim()) else {
        return Adapter {
            readiness: Readiness::NotReady,
            card: String::new(),
        };
    };
    if field(&doc, "event") != "doctor" {
        return Adapter {
            readiness: Readiness::NotReady,
            card: String::new(),
        };
    }
    let device = field(&doc, "device").to_ascii_lowercase();
    let card = CARDS
        .iter()
        .find(|(id, _)| *id == device)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| field(&doc, "driver").to_string());
    let missing: Vec<&str> = doc
        .get("missing")
        .and_then(Json::as_array)
        .map(|items| items.iter().map(|m| field(m, "id")).collect())
        .unwrap_or_default();
    let readiness = if doc.get("hardware").and_then(Json::as_bool) != Some(true) {
        Readiness::NoCard
    } else if field(&doc, "status") == "broken" {
        Readiness::Broken
    } else if doc.get("ready").and_then(Json::as_bool) == Some(true) && exit_code == 0 {
        Readiness::Ready
    } else if field(&doc, "status") == "untested" {
        Readiness::Untested
    } else if missing.contains(&"backend") {
        Readiness::NoService
    } else {
        Readiness::NotReady
    };
    Adapter { readiness, card }
}

// The Wi-Fi adapter fact's value, in the board's "Intel AX210, works with AirDrop" shape.
pub fn adapter_value(adapter: &Adapter, i18n: &I18n) -> String {
    let key = match adapter.readiness {
        Readiness::Checking => return i18n.tr("plugins.airdrop.adapter.checking"),
        Readiness::Missing => return i18n.tr("plugins.airdrop.adapter.missing"),
        Readiness::NoCard => return i18n.tr("plugins.airdrop.adapter.no_card"),
        Readiness::Ready => "plugins.airdrop.adapter.works",
        Readiness::Broken => "plugins.airdrop.adapter.broken",
        Readiness::Untested => "plugins.airdrop.adapter.untested",
        Readiness::NoService => "plugins.airdrop.adapter.no_service",
        Readiness::NotReady => "plugins.airdrop.adapter.not_ready",
    };
    i18n.tr_args(key, &[&adapter.card])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Delivered,
    Declined,
    Failed(String),
}

// One file names the file and the device; several are counted, as a LocalSend send says it.
pub fn sending(i18n: &I18n, peer: &str, paths: &[String]) -> String {
    let what = match paths {
        [only] => only.rsplit('/').next().unwrap_or(only).to_string(),
        _ => i18n.trn("items.count", paths.len() as i64),
    };
    i18n.tr_args("send.providers.airdrop_sending", &[&what, peer])
}

// The device's answer in the status bar; AirDrop's own reason rides the argument slot untranslated.
pub fn said(i18n: &I18n, peer: &str, verdict: &Verdict) -> String {
    match verdict {
        Verdict::Delivered => i18n.tr("send.providers.airdrop_delivered"),
        Verdict::Declined => i18n.tr_args("send.providers.airdrop_declined", &[peer]),
        Verdict::Failed(reason) if reason.is_empty() => {
            i18n.tr("send.providers.airdrop_unfinished")
        }
        Verdict::Failed(reason) => i18n.tr_args("send.providers.airdrop_reason", &[reason]),
    }
}

// A radio that would not come up, in the window's own sentence.
pub fn radio_failed(i18n: &I18n, why: &str) -> String {
    match why {
        "" => i18n.tr("send.providers.airdrop_radio_failed"),
        why => i18n.tr_args("send.providers.airdrop_reason", &[why]),
    }
}

// Sample output: {"c":"airdrop","op":"send","id":3,"peer":"86:08:04:8a:2b:f4","name":"Jane's iPhone","paths":["/a/b.png"]}, sent by handle.
pub fn send_line(id: u64, peer: &str, name: &str, paths: &[String], menu_id: u64) -> String {
    let files: Vec<String> = paths
        .iter()
        .map(|p| format!("\"{}\"", crate::json::escape(p)))
        .collect();
    let menu = if menu_id == 0 { String::new() } else { format!(r#","menuId":{menu_id}"#) };
    format!(
        r#"{{"c":"airdrop","op":"send","id":{id},"peer":"{}","name":"{}","paths":[{}]{menu}}}"#,
        crate::json::escape(peer),
        crate::json::escape(name),
        files.join(",")
    )
}

// Sample input: {"t":"airdropsent","id":3,"ok":false,"code":"declined","reason":""}, read as its id, code and reason.
pub fn sent(line: &str) -> Option<(u64, String, String)> {
    let doc = jsondoc::parse(line).ok()?;
    if doc.get("t").and_then(Json::as_str) != Some("airdropsent") {
        return None;
    }
    let id = doc
        .get("id")
        .and_then(Json::as_f64)
        .filter(|n| *n >= 0.0 && n.fract() == 0.0)? as u64;
    Some((
        id,
        field(&doc, "code").to_string(),
        field(&doc, "reason").to_string(),
    ))
}

// The status bar's sentence for a finished send; a cancel says nothing, the jobs list already showed it.
pub fn sent_said(i18n: &I18n, peer: &str, code: &str, reason: &str) -> Option<String> {
    Some(match code {
        "delivered" => said(i18n, peer, &Verdict::Delivered),
        "declined" => said(i18n, peer, &Verdict::Declined),
        "cancelled" => return None,
        "stale" => i18n.tr("send.providers.menu_stale"),
        "missing" => i18n.tr_args(
            "send.providers.airdrop_reason",
            &[&i18n.tr("plugins.airdrop.adapter.missing")],
        ),
        _ => said(i18n, peer, &Verdict::Failed(reason.to_string())),
    })
}

#[cfg(test)]
#[path = "airdrop_tests.rs"]
mod tests;
