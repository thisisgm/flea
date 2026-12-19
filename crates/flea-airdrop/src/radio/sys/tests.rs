use super::*;
use std::net::Ipv6Addr;

#[test]
fn if_inet6_gives_the_link_local_and_its_state() {
    let text = "\
00000000000000000000000000000001 01 80 10 80       lo
fe80000000000000840804fffe8a2bf4 05 40 20 c0    awdl0
20010db8000000000000000000000001 05 40 00 80    awdl0
fe80000000000000840804fffe8a2bf5 06 40 20 80     mon0
";
    let (addr, tentative) = parse_if_inet6(text, "awdl0").unwrap();
    assert_eq!(
        addr,
        "fe80::8408:4ff:fe8a:2bf4".parse::<Ipv6Addr>().unwrap()
    );
    assert!(tentative);
    let (_, tentative) = parse_if_inet6(text, "mon0").unwrap();
    assert!(!tentative);
    assert_eq!(parse_if_inet6(text, "lo"), None, "not link scope");
    assert_eq!(parse_if_inet6(text, "wlan0"), None);
}
