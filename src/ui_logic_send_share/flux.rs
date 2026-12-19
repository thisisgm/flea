//! The local Flux CLI contract. Network transport and pairing are owned by Flux.
use crate::bytename;
use crate::jsondoc::{self, Json};

pub const COMMAND: &str = "flux-cli";
pub const STATUS_ARGS: [&str; 2] = ["status", "--json"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub label: String,
    pub device_type: String,
    pub online: bool,
    pub address: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncomingTransfer {
    pub id: String,
    pub device_name: String,
    pub name: String,
    pub path: String,
    pub state: String,
    pub time: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub peers: Vec<Peer>,
    pub download_dir: String,
    pub recent_received: Vec<IncomingTransfer>,
    pub reason: String,
    pub code: String,
}

impl Status {
    pub fn receiving(&self) -> bool {
        matches!(self.code.as_str(), "" | "noPeers")
    }
}

fn field<'a>(data: &'a Json, key: &str) -> &'a str {
    data.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn records<'a>(data: &'a Json, key: &str) -> &'a [Json] {
    data.get(key).and_then(Json::as_array).unwrap_or_default()
}

fn unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|&c| !unsafe_char(c))
        .take(256)
        .collect::<String>()
        .trim()
        .into()
}

fn valid_id(id: &str) -> bool {
    !id.trim().is_empty() && !id.chars().any(unsafe_char)
}

fn absolute(path: &str) -> bool {
    path.starts_with('/') && !path.contains('\0')
}

fn peers(data: &Json) -> Vec<Peer> {
    let mut peers: Vec<_> = records(data, "devices")
        .iter()
        .filter_map(|device| {
            let id = field(device, "id");
            (device.get("paired").and_then(Json::as_bool) == Some(true) && valid_id(id)).then(
                || Peer {
                    id: id.into(),
                    label: clean(field(device, "name")),
                    device_type: clean(field(device, "type")),
                    online: device.get("online").and_then(Json::as_bool) == Some(true),
                    address: clean(field(device, "ip")),
                },
            )
        })
        .collect();
    peers.sort_by_cached_key(|p| {
        (
            !p.online,
            p.label.to_lowercase(),
            p.label.clone(),
            p.id.clone(),
        )
    });
    let mut seen = std::collections::HashSet::new();
    peers.retain(|p| seen.insert(p.id.clone()));
    peers
}

pub fn parse_peers(raw: &str) -> Vec<Peer> {
    jsondoc::parse(raw)
        .map(|data| peers(&data))
        .unwrap_or_default()
}

pub fn status(raw: &str, exit_code: i32, error: &str) -> Status {
    if exit_code != 0 {
        let code = if error.contains("fluxd is off") {
            "off"
        } else if error.contains("fluxd does not run") || error.contains("cannot connect to fluxd")
        {
            "stopped"
        } else {
            "statusFailed"
        };
        return Status {
            code: code.into(),
            reason: clean(error),
            ..Status::default()
        };
    }
    let Ok(data) = jsondoc::parse(raw) else {
        return invalid();
    };
    // Go encodes a nil devices slice as null, including when no phone has been paired.
    if !matches!(data.get("devices"), Some(Json::Arr(_) | Json::Null)) {
        return invalid();
    }
    let peers = peers(&data);
    let download_dir = data
        .get("settings")
        .map_or("", |settings| field(settings, "downloadDir"));
    let download_dir = absolute(download_dir).then_some(download_dir);
    let mut recent_received: Vec<_> = records(&data, "transfers")
        .iter()
        .filter(|item| field(item, "dir") == "in")
        .map(|item| {
            let path = field(item, "path");
            IncomingTransfer {
                id: clean(field(item, "id")),
                device_name: clean(field(item, "deviceName")),
                name: clean(field(item, "name")),
                path: if absolute(path) {
                    path.into()
                } else {
                    String::new()
                },
                state: clean(field(item, "state")),
                time: item
                    .get("time")
                    .and_then(|value| match value {
                        Json::Num(number) => number.parse().ok(),
                        _ => None,
                    })
                    .unwrap_or_default(),
            }
        })
        .collect();
    recent_received.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
    recent_received.truncate(20);
    let code = if peers.is_empty() { "noPeers" } else { "" };
    Status {
        peers,
        download_dir: download_dir.unwrap_or_default().into(),
        recent_received,
        reason: String::new(),
        code: code.into(),
    }
}

fn invalid() -> Status {
    Status {
        code: "invalid".into(),
        ..Status::default()
    }
}

pub fn send_args(device_id: &str, paths: &[String]) -> Option<Vec<String>> {
    // Go's JSON IPC would replace non-UTF-8 bytes, potentially naming a different file.
    if !valid_id(device_id)
        || paths.is_empty()
        || paths
            .iter()
            .any(|path| !bytename::text_path(path).to_str().is_some_and(absolute))
    {
        return None;
    }
    let mut args = vec![format!("--device={device_id}"), "send".into()];
    args.extend_from_slice(paths);
    Some(args)
}

#[cfg(test)]
#[path = "flux_tests.rs"]
mod tests;
