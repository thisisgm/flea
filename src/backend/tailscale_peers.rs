//! The machines of one `tailscale status --json` answer that a file manager can use.
use crate::backend::nearbyrows::{status::stream, valid_discovery_host};
use flea::tailnet_address::{tailscale_v4, tailscale_v6};
use flea::ui_logic_rail_places::plugin::{unsafe_text, ROWS_MAX, TEXT_MAX};
use flea::ui_logic_send_share::taildrop::FILE_SHARING;
use std::collections::BTreeMap;

const MULLVAD: &str = ".mullvad.ts.net";
// A status answer names more peers than this only when it is broken.
const MAX_PEERS: usize = 10_000;

/// One machine, its host already chosen: the MagicDNS name, or the Tailscale IPv4 where MagicDNS is off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Machine {
    pub id: String,
    pub label: String,
    pub dns: String,
    pub ip: String,
    pub ip6: String,
    pub os: String,
    pub online: bool,
    pub taildrop: bool,
}

impl Machine {
    pub fn host(&self) -> &str {
        if self.dns.is_empty() {
            &self.ip
        } else {
            &self.dns
        }
    }
}

#[derive(Default)]
struct Own {
    online: bool,
    user: String,
    sharing: bool,
}

#[derive(Default)]
struct Peer {
    id: String,
    host_name: String,
    dns: String,
    os: String,
    user: String,
    target: String,
    refusal: String,
    addresses: Vec<String>,
    online: bool,
    hidden: bool,
}

// A UserID is a number in every release; the raw token compares it without a float.
fn token(raw: &str) -> String {
    raw.trim_matches('"').to_owned()
}

fn string(raw: &str) -> String {
    stream::text(raw).unwrap_or_default()
}

// Sample input: ["100.64.0.7","fd7a:115c:a1e0::7"]
fn strings(raw: &str) -> Vec<String> {
    let Ok(doc) = flea::jsondoc::parse(raw) else {
        return Vec::new();
    };
    let items = doc.as_array().unwrap_or_default().iter();
    items
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect()
}

// Sample input: {"Online":true,"UserID":7,"CapMap":{"https://tailscale.com/cap/file-sharing":null}}
fn own(raw: &str, keep_going: &mut dyn FnMut() -> bool) -> Result<Own, &'static str> {
    let mut own = Own::default();
    if !raw.starts_with('{') {
        return Ok(own);
    }
    stream::object(raw, keep_going, |key, raw, keep_going| {
        match key.as_str() {
            "Online" => own.online = raw == "true",
            "UserID" => own.user = token(raw),
            // An older CLI lists the same capability in an array.
            "Capabilities" => own.sharing |= strings(raw).iter().any(|cap| cap == FILE_SHARING),
            "CapMap" if raw.starts_with('{') => {
                stream::object(raw, keep_going, |cap, _, _| {
                    own.sharing |= cap == FILE_SHARING;
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(own)
}

// Sample input: {"ID":"n1","HostName":"NAS","DNSName":"nas.tail.ts.net.","TailscaleIPs":["100.64.0.7"],"OS":"linux","Online":true}
fn peer(raw: &str, keep_going: &mut dyn FnMut() -> bool) -> Result<Option<Peer>, &'static str> {
    if !raw.starts_with('{') {
        return Ok(None);
    }
    let mut peer = Peer::default();
    let (mut expired, mut sharee) = (false, false);
    stream::object(raw, keep_going, |key, raw, _| {
        match key.as_str() {
            "ID" => peer.id = string(raw),
            "HostName" => peer.host_name = string(raw),
            "DNSName" => peer.dns = string(raw),
            "OS" => peer.os = string(raw),
            "UserID" => peer.user = token(raw),
            "TaildropTarget" => peer.target = token(raw),
            "NoFileSharingReason" => peer.refusal = string(raw),
            "TailscaleIPs" => peer.addresses = strings(raw),
            "Online" => peer.online = raw == "true",
            "Expired" => expired = raw == "true",
            "ShareeNode" => sharee = raw == "true",
            _ => {}
        }
        Ok(())
    })?;
    // Tailscale names an Apple TV apart from iOS, and it serves no files either.
    let mobile = ["ios", "android", "tvos"]
        .iter()
        .any(|os| peer.os.eq_ignore_ascii_case(os));
    let dns = peer.dns.trim_end_matches('.').to_ascii_lowercase();
    peer.hidden = expired || sharee || mobile || dns.ends_with(MULLVAD);
    peer.dns = dns;
    Ok(Some(peer))
}

fn first(addresses: &[String], wanted: impl Fn(&str) -> bool) -> String {
    addresses
        .iter()
        .find(|ip| wanted(ip))
        .cloned()
        .unwrap_or_default()
}

fn plain(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= TEXT_MAX && !unsafe_text(text)
}

fn machine(key: String, peer: Peer, own: &Own, magic_dns: bool) -> Option<Machine> {
    if peer.hidden {
        return None;
    }
    let short = peer.dns.split('.').next().unwrap_or_default().to_owned();
    let named = plain(&peer.host_name) && !peer.host_name.eq_ignore_ascii_case("localhost");
    let ip = first(&peer.addresses, tailscale_v4);
    let label = [&peer.host_name, &short, &ip]
        .into_iter()
        .skip(usize::from(!named))
        .find(|text| plain(text))?
        .trim()
        .to_owned();
    let usable = magic_dns && valid_discovery_host(&peer.dns);
    let taildrop = own.sharing
        && peer.online
        && peer.refusal.is_empty()
        && match peer.target.as_str() {
            "" | "0" => !own.user.is_empty() && peer.user == own.user,
            target => target == "1",
        };
    let found = Machine {
        id: if plain(&peer.id) { peer.id } else { key },
        label,
        dns: if usable { peer.dns } else { String::new() },
        ip,
        ip6: first(&peer.addresses, tailscale_v6),
        os: if plain(&peer.os) {
            peer.os
        } else {
            String::new()
        },
        online: peer.online,
        taildrop,
    };
    (plain(&found.id) && !found.host().is_empty()).then_some(found)
}

/// The machines the rail lists, online first, each half by name; none unless this computer is itself online.
pub(super) fn machines(
    input: &str,
    offline: bool,
    keep_going: &mut dyn FnMut() -> bool,
) -> Result<Vec<Machine>, &'static str> {
    let (mut state, mut own_raw, mut peers, mut magic_dns) = ("", "", "{}", true);
    stream::object(input, keep_going, |key, raw, keep_going| {
        match key.as_str() {
            "BackendState" => state = raw,
            "Self" => own_raw = raw,
            "Peer" => peers = raw,
            "CurrentTailnet" if raw.starts_with('{') => {
                stream::object(raw, keep_going, |key, raw, _| {
                    if key == "MagicDNSEnabled" {
                        magic_dns = raw != "false";
                    }
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    })?;
    let own = own(own_raw, keep_going)?;
    if stream::text(state).as_deref() != Some("Running") || !own.online || !peers.starts_with('{') {
        return Ok(Vec::new());
    }
    let mut found = BTreeMap::new();
    stream::object(peers, keep_going, |key, raw, keep_going| {
        let machine = peer(raw, keep_going)?.and_then(|peer| machine(key, peer, &own, magic_dns));
        if let Some(machine) = machine.filter(|_| found.len() < MAX_PEERS) {
            found.insert(machine.id.clone(), machine);
        }
        Ok(())
    })?;
    let mut found: Vec<Machine> = found.into_values().collect();
    // An offline machine still owns its name, so one online under the same name never passes for it.
    tell_apart(&mut found);
    found.retain(|machine| offline || machine.online);
    found.sort_by_cached_key(|m| {
        (
            !m.online,
            m.label.to_lowercase(),
            m.label.clone(),
            m.id.clone(),
        )
    });
    found.truncate(ROWS_MAX);
    Ok(found)
}

// Two machines may share a host name; their MagicDNS names or addresses never do.
fn tell_apart(found: &mut [Machine]) {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for machine in found.iter() {
        *seen.entry(machine.label.to_lowercase()).or_default() += 1;
    }
    for machine in found.iter_mut() {
        if seen[&machine.label.to_lowercase()] > 1 {
            let host = machine.host();
            let name = if machine.dns.is_empty() {
                host
            } else {
                host.split('.').next().unwrap_or(host)
            };
            machine.label = name.to_owned();
        }
    }
}

#[cfg(test)]
#[path = "tailscale_peers_tests.rs"]
mod tests;
