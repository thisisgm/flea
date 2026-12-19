use std::{fs, net::Ipv6Addr};

const TENTATIVE: u32 = 0x40;

/// The interface's IPv6 link-local address, and whether it's still
/// tentative (in duplicate address detection).
pub fn link_local(iface: &str) -> Option<(Ipv6Addr, bool)> {
    parse_if_inet6(&fs::read_to_string("/proc/net/if_inet6").ok()?, iface)
}

/// The link-local line for `iface` in `/proc/net/if_inet6`: address, index,
/// prefix length, scope, flags and name, in hex but for the name.
pub fn parse_if_inet6(text: &str, iface: &str) -> Option<(Ipv6Addr, bool)> {
    text.lines().find_map(|line| {
        let f: Vec<_> = line.split_whitespace().collect();
        let [addr, _, _, scope, flags, name] = f[..] else {
            return None;
        };
        if name != iface || scope != "20" {
            return None;
        }
        let addr = u128::from_str_radix(addr, 16).ok()?;
        let flags = u32::from_str_radix(flags, 16).ok()?;
        Some((Ipv6Addr::from(addr), flags & TENTATIVE != 0))
    })
}
