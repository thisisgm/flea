use super::{
    networkaddress::{self, Address},
    Row, MAX_LINE, MAX_ROWS,
};
use std::net::IpAddr;

pub const SOURCE: &str = "gio";
pub const ARGS: [&str; 5] = [
    "list",
    "-u",
    "-a",
    "standard::display-name,standard::target-uri",
    "network:///",
];
const NAME: &str = "standard::display-name=";
const TARGET: &str = "standard::target-uri=";
// GVFS lists these beside the servers, and each opens another folder of names rather than a host.
const FOLDERS: [&str; 5] = [
    "smb-root",
    "smb-workgroup-",
    "dnssd-local",
    "dnssd-domain-",
    "wsdd-root",
];

// GVFS merges its SMB browse, DNS-SD and WS-Discovery answers into one folder, already resolved in target-uri.
// Sample input, tab separated: network:///dnssd-server-NAS._smb._tcp	0	(shortcut)	standard::display-name=My NAS standard::target-uri=smb://nas.local:445/
pub fn hosts(text: &str) -> Vec<Row> {
    text.lines()
        .filter(|line| line.len() <= MAX_LINE)
        .filter_map(host)
        .take(MAX_ROWS)
        .collect()
}

fn host(line: &str) -> Option<Row> {
    let mut fields = line.splitn(4, '\t');
    let entry = fields.next()?.strip_prefix("network:///")?;
    if FOLDERS.iter().any(|folder| entry.starts_with(folder)) {
        return None;
    }
    let attributes = fields.nth(2)?;
    // gio prints the name first and the address last, so a name spelling out either key changes nothing.
    let (name, target) = attributes.rsplit_once(TARGET)?;
    let address = address(target.trim_end())?;
    let name = name
        .trim_end()
        .strip_prefix(NAME)
        .unwrap_or_default()
        .trim();
    if name.chars().any(char::is_control) {
        return None;
    }
    let name = if name.is_empty() {
        address.host.clone()
    } else {
        name.into()
    };
    Some(Row {
        name,
        source: SOURCE,
        address,
        resolved: Vec::new(),
    })
}

// A dav+sd or afp target names a service, not a host the card can open; avahi-browse resolves the WebDAV ones.
fn address(target: &str) -> Option<Address> {
    let (scheme, rest) = target.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    // The typed-address parser takes ftps alone, whose port and fields plain ftp shares.
    let parsed = if scheme == "ftp" { "ftps" } else { &scheme };
    let mut address = networkaddress::parse(&format!("{parsed}://{rest}")).ok()?;
    if !super::valid_discovery_host(&address.host) {
        return None;
    }
    // A login announced over the network is never filled in, and dropping it gives both sources one address.
    if !address.user.is_empty() {
        let path = networkaddress::encode(&address.path, true);
        address = networkaddress::parse(&format!(
            "{parsed}://{}:{}{path}",
            address.host, address.port
        ))
        .ok()?;
    }
    if scheme == "ftp" {
        address.uri = address.uri.replacen("ftps://", "ftp://", 1);
        (address.scheme, address.protocol) = (scheme, "FTP".into());
    }
    Some(address)
}

// One server on one endpoint: the same host, or an IP address that is the other row's.
pub fn same_server(a: &Row, b: &Row) -> bool {
    let (left, right) = (&a.address, &b.address);
    (&left.scheme, left.port, &left.path) == (&right.scheme, right.port, &right.path)
        && match (ip(&left.host), ip(&right.host)) {
            (None, None) => same_name(&left.host, &right.host),
            (Some(left), Some(right)) => left == right,
            // Only an address avahi resolved proves it; servers may share a display name.
            (Some(ip), None) => b.resolved.contains(&ip),
            (None, Some(ip)) => a.resolved.contains(&ip),
        }
}

// Sample input: "nas" from SMB browsing is "nas.local" from mDNS, but "nas.site-a.example" is not "nas.site-b.example".
fn same_name(left: &str, right: &str) -> bool {
    let first = |host: &str| host.split('.').next().unwrap_or(host).to_ascii_lowercase();
    left.eq_ignore_ascii_case(right)
        || (!(qualified(left) && qualified(right)) && first(left) == first(right))
}

// True for a name in a domain of its own: "nas.example" and "nas.office.local", not "nas", "nas.local" or an address.
pub fn qualified(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    ip(&host).is_none() && host.strip_suffix(".local").unwrap_or(&host).contains('.')
}

// Sample input: "192.0.2.1" and "[2001:db8::1]"; None for "nas.local".
fn ip(host: &str) -> Option<IpAddr> {
    host.trim_matches(['[', ']']).parse().ok()
}

#[cfg(test)]
#[path = "nearbygio_tests.rs"]
mod tests;
