//! One `owly browse` row read as a device: its name and the AWDL MAC `owly send --mac` takes.

use super::airdrop::RECEIVE_PORT;

// owly's `MacAddr::link_local` puts a MAC in fe80::/64 alone, so that is the only prefix `--mac` can knock.
const LINK_LOCAL_PREFIX: [u8; 8] = [0xfe, 0x80, 0, 0, 0, 0, 0, 0];
// Modified EUI-64 puts these two bytes between the MAC's halves.
const EUI64_FILLER: [u8; 2] = [0xff, 0xfe];
// Modified EUI-64 flips the universal/local bit of the MAC's first byte.
const UNIVERSAL_LOCAL_BIT: u8 = 0x02;
const MAC_OCTETS: usize = 6;

// One receiver that answered, the name its owner gave it, and the handle `owly send --mac` reaches it by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    // The AWDL MAC the row's link-local encodes, lowercase as owly prints it.
    pub id: String,
    pub name: String,
    // An iPhone, iPad or iPod draws the phone mark, anything else the laptop mark; owly prints no model.
    pub phone: bool,
}

// Sample input: `3a9f0c2be41d   "Jane's iPhone" ([fe80::8408:4ff:fe8a:2bf4%4]:8770)`, the name in Rust's Debug quoting.
pub fn browse_line(line: &str) -> Option<Peer> {
    let quote = line.find('"')?;
    let row = line[..quote].trim();
    let (name, rest) = quoted(&line[quote..])?;
    let socket = rest.trim().strip_prefix("([")?.strip_suffix(')')?;
    let (address, port) = socket.split_once(']')?;
    let port = port.strip_prefix(':')?;
    if row.is_empty()
        || name.is_empty()
        || !port.bytes().all(|byte| byte.is_ascii_digit())
        || port.parse::<u16>().ok()? != RECEIVE_PORT
    {
        return None;
    }
    let id = eui64_mac(address)?;
    if is_mac(row) && !row.eq_ignore_ascii_case(&id) {
        return None;
    }
    let phone = browse_name_is_phone(&name);
    Some(Peer { id, name, phone })
}

// An iPhone, iPad or iPod by its owner's name for it, the only hint a device gives.
pub(crate) fn browse_name_is_phone(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["iphone", "ipad", "ipod"]
        .iter()
        .any(|word| lower.contains(word))
}

// Six pairs of hex digits joined by colons, as owly prints an AWDL peer's instance and `--mac` parses one.
pub fn is_mac(text: &str) -> bool {
    text.split(':').count() == MAC_OCTETS
        && text
            .split(':')
            .all(|pair| pair.len() == 2 && pair.chars().all(|c| c.is_ascii_hexdigit()))
}

// Sample input: `fe80::8408:4ff:fe8a:2bf4%4` gives `86:08:04:8a:2b:f4`, the universal bit flipped back.
fn eui64_mac(address: &str) -> Option<String> {
    let bare = address.split_once('%').map_or(address, |(addr, _)| addr);
    let ip: core::net::Ipv6Addr = bare.parse().ok()?;
    let o = ip.octets();
    if o[..8] != LINK_LOCAL_PREFIX || o[11..13] != EUI64_FILLER {
        return None;
    }
    let mac = [o[8] ^ UNIVERSAL_LOCAL_BIT, o[9], o[10], o[13], o[14], o[15]];
    Some(
        mac.iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

// Sample input: `"Jane's \"B\" iPhone" ([fe80::1]:8770)`, a Rust Debug string first; gives the name and what follows it.
pub(crate) fn quoted(text: &str) -> Option<(String, &str)> {
    let mut name = String::new();
    let mut chars = text.strip_prefix('"')?.chars();
    loop {
        match chars.next()? {
            '"' => return Some((name, chars.as_str())),
            '\\' => name.push(unescape(&mut chars)?),
            c => name.push(c),
        }
    }
}

fn unescape(chars: &mut std::str::Chars) -> Option<char> {
    Some(match chars.next()? {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        '0' => '\0',
        'u' => {
            if chars.next()? != '{' {
                return None;
            }
            let hex: String = chars.by_ref().take_while(|c| *c != '}').collect();
            char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
        }
        other => other,
    })
}
