//! The two ranges Tailscale numbers its machines from; WireGuard vouches for no address outside them.
use std::net::{Ipv4Addr, Ipv6Addr};

/// Every machine's IPv4 address comes from 100.64.0.0/10.
// Sample input: "100.64.0.7" passes, "10.0.0.1" does not.
pub fn tailscale_v4(text: &str) -> bool {
    text.parse::<Ipv4Addr>()
        .is_ok_and(|ip| ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64)
}

/// Every machine's IPv6 address comes from Tailscale's own unique local prefix, fd7a:115c:a1e0::/48.
// Sample input: "fd7a:115c:a1e0::7" passes, "fe80::1" does not.
pub fn tailscale_v6(text: &str) -> bool {
    text.parse::<Ipv6Addr>()
        .is_ok_and(|ip| ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_address_tailscale_hands_out_is_one_of_its_own() {
        for ip in ["100.64.0.0", "100.64.0.7", "100.127.255.255"] {
            assert!(tailscale_v4(ip), "{ip}");
        }
        for ip in ["100.63.255.255", "100.128.0.0", "10.0.0.1", "", "nas"] {
            assert!(!tailscale_v4(ip), "{ip}");
        }
        for ip in ["fd7a:115c:a1e0::7", "fd7a:115c:a1e0:ab12:4843:cd96::1"] {
            assert!(tailscale_v6(ip), "{ip}");
        }
        for ip in [
            "fe80::1",
            "2001:db8::1",
            "::1",
            "fd7a::7",
            "fd7a:115c:a1e1::7",
            "::ffff:100.64.0.7",
            "100.64.0.7",
            "",
        ] {
            assert!(!tailscale_v6(ip), "{ip}");
        }
    }
}
