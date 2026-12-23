use super::*;

// Sample input: machine("nas", "nas-1", true, r#""100.64.0.7""#) reports its own name beside the one the tailnet gave it.
fn machine(host: &str, dns: &str, online: bool, addresses: &str) -> String {
    format!(
        r#""key:{dns}":{{"HostName":"{host}","DNSName":"{dns}.tail.ts.net.","OS":"linux","TailscaleIPs":[{addresses}],"Online":{online}}}"#
    )
}

fn found(offline: bool, peers: &[String]) -> Vec<Machine> {
    let peers = peers.join(",");
    let status = format!(
        r#"{{"BackendState":"Running","Self":{{"Online":true,"UserID":7}},"Peer":{{{peers}}}}}"#
    );
    machines(&status, offline, &mut || true).unwrap()
}

#[test]
fn an_ipv6_address_outside_tailscales_own_prefix_is_dropped() {
    let ip6 = |addresses: &str| {
        let found = found(false, &[machine("nas", "nas", true, addresses)]);
        found[0].ip6.clone()
    };
    for bad in ["fe80::1", "2001:db8::1", "::1", "fd7a:115c:a1e1::7"] {
        assert_eq!(ip6(&format!(r#""100.64.0.7","{bad}""#)), "", "{bad}");
    }
    assert_eq!(
        ip6(r#""100.64.0.7","2001:db8::1","fd7a:115c:a1e0::7""#),
        "fd7a:115c:a1e0::7"
    );
}

#[test]
fn an_online_machine_never_passes_for_an_offline_one_of_the_same_name() {
    let peers = [
        machine("nas", "nas", false, r#""100.64.0.7""#),
        machine("nas", "nas-1", true, r#""100.64.0.8""#),
    ];
    let labels = |offline| {
        let found = found(offline, &peers);
        found.into_iter().map(|m| m.label).collect::<Vec<_>>()
    };
    assert_eq!(labels(false), ["nas-1"]);
    assert_eq!(labels(true), ["nas-1", "nas"]);
}
