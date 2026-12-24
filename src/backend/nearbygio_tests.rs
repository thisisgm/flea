use super::super::{avahi, deduplicate, tailscale, valid_discovery_host};
use super::*;

// Sample input: ("dnssd-server-NAS", "My NAS", "smb://nas.local:445/") as gio list prints it.
fn line(entry: &str, name: &str, target: &str) -> String {
    format!("network:///{entry}\t0\t(shortcut)\t{NAME}{name} {TARGET}{target}\n")
}

fn uris(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.address.uri.as_str()).collect()
}

#[test]
fn every_card_scheme_parses_from_its_target_uri() {
    for (target, uri, port) in [
        ("smb://NAS/", "smb://nas/", 445),
        ("smb://my_nas.local:445/", "smb://my_nas.local/", 445),
        (
            "nfs://nas.local:2049/export",
            "nfs://nas.local/export",
            2049,
        ),
        ("sftp://gm@nas.local:2222/", "sftp://nas.local:2222/", 2222),
        (
            "dav://nas.local:5005/docs",
            "dav://nas.local:5005/docs",
            5005,
        ),
        ("davs://nas.local/", "davs://nas.local/", 443),
        ("ftp://admin@192.0.2.7:21/pub", "ftp://192.0.2.7/pub", 21),
        ("ftps://nas.local:21/", "ftps://nas.local/", 21),
        ("smb://[2001:db8::1]:445/", "smb://[2001:db8::1]/", 445),
    ] {
        let rows = hosts(&line("dnssd-server-x", "Büro NAS", target));
        assert_eq!(uris(&rows), [uri], "{target}");
        let row = &rows[0];
        assert_eq!(
            (&*row.name, row.source, row.address.port),
            ("Büro NAS", SOURCE, port)
        );
        assert!(
            row.address.user.is_empty(),
            "an announced login is never filled in"
        );
        assert_eq!(row.address.scheme, target.split_once(':').unwrap().0);
    }
}

#[test]
fn folders_services_and_hostile_lines_are_not_hosts() {
    for (entry, target) in [
        ("smb-root", "smb:///"),
        ("smb-workgroup-HOME", "smb://home/"),
        ("dnssd-local", "dns-sd://local/"),
        ("dnssd-domain-example.org", "dns-sd://example.org/"),
        ("wsdd-root", "wsdd:///"),
        ("dnssd-server-NAS", "dav+sd://NAS._webdav._tcp.local"),
        ("dnssd-server-NAS", "afp://nas.local:548/"),
        ("dnssd-server-NAS", "smb://-option/"),
        ("dnssd-server-NAS", "smb://nas..local/"),
        ("dnssd-server-NAS", "smb://a@b@c/"),
        ("dnssd-server-NAS", "smb://nas.local:0/"),
        ("dnssd-server-NAS", "smb://fe80::1%eth0/"),
        ("dnssd-server-NAS", "nas.local"),
    ] {
        assert!(
            hosts(&line(entry, "NAS", target)).is_empty(),
            "{entry} {target}"
        );
    }
    for text in [
        "",
        "network:///x",
        "network:///x\t0\t(shortcut)",
        "network:///x\t0\t(shortcut)\tstandard::display-name=NAS",
        "file:///x\t0\t(shortcut)\tstandard::target-uri=smb://nas/",
    ] {
        assert!(hosts(text).is_empty(), "{text}");
    }
    assert!(hosts(&line("x", &"n".repeat(9000), "smb://nas/")).is_empty());
    let spoof = hosts(&line(
        "x",
        "a standard::target-uri=smb://evil/",
        "smb://nas/",
    ));
    assert_eq!(uris(&spoof), ["smb://nas/"]);
    let unnamed = hosts("network:///x\t0\t(shortcut)\tstandard::target-uri=smb://nas/\n");
    assert_eq!(unnamed[0].name, "nas");
    let many: String = (0..500)
        .map(|n| line("x", "n", &format!("smb://h{n}/")))
        .collect();
    assert_eq!(hosts(&many).len(), MAX_ROWS);
}

#[test]
fn a_server_another_source_named_is_listed_once() {
    let named = || {
        avahi(
            "=;eth0;IPv4;My NAS;_smb._tcp;local;nas.local;192.0.2.1;445;\n",
            "_smb._tcp",
        )
    };
    assert_eq!(named().len(), 1);
    for (name, target) in [
        ("My NAS", "smb://nas.local:445/"),
        ("NAS", "smb://NAS/"),
        ("my nas", "smb://192.0.2.1/"),
    ] {
        let mut rows = hosts(&line("x", name, target));
        rows.extend(named());
        let rows = deduplicate(rows);
        assert_eq!(uris(&rows), ["smb://nas.local/"], "{target}");
        assert_eq!((rows[0].source, &*rows[0].name), ("mdns", "My NAS"));
    }
    let mut rows = named();
    for (name, target) in [
        ("My NAS", "smb://other.local/"),
        ("Office", "smb://192.0.2.9/"),
        ("Office", "smb://192.0.2.10/"),
        ("My NAS", "sftp://nas.local/"),
        ("My NAS", "smb://nas.local/photos"),
    ] {
        rows.extend(hosts(&line("x", name, target)));
    }
    assert_eq!(
        deduplicate(rows).len(),
        6,
        "another host, protocol or folder stays its own row"
    );
}

#[test]
fn servers_in_different_domains_stay_apart_and_a_short_name_joins_either() {
    let (a, b) = ("smb://nas.site-a.example/", "smb://nas.site-b.example/");
    let found = |targets: &[&str], named: &str| {
        let text: String = targets.iter().map(|uri| line("x", "NAS", uri)).collect();
        let mut rows = hosts(&text);
        if !named.is_empty() {
            let answer = format!("=;eth0;IPv4;NAS;_smb._tcp;local;{named};192.0.2.1;445;\n");
            rows.extend(avahi(&answer, "_smb._tcp"));
        }
        let rows = deduplicate(rows);
        uris(&rows)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(found(&[a, b], ""), [a, b]);
    assert_eq!(found(&[b], "nas.site-a.example"), [a, b]);
    assert_eq!(
        found(&["smb://NAS.Site-A.example/"], "nas.site-a.example"),
        [a]
    );
    for short in ["smb://nas/", "smb://nas.local/"] {
        assert_eq!(found(&[short], "nas.site-a.example"), [a], "{short}");
        // Whichever GVFS lists first, the short name never swallows both servers.
        assert_eq!(found(&[short, a, b], ""), [a, b], "{short}");
    }
    let sites = ["smb://nas.site-a.local/", "smb://nas.site-b.local/"];
    assert_eq!(
        found(&sites, ""),
        sites,
        "a domain may itself end in .local"
    );
}

#[test]
fn an_address_joins_the_server_that_resolved_to_it_and_no_namesake() {
    let answer = |family: &str, ip: &str| {
        format!("=;eth0;{family};NAS;_smb._tcp;local;nas.local;{ip};445;\n")
    };
    let v4 = answer("IPv4", "192.0.2.1");
    let both = format!("{v4}{}", answer("IPv6", "2001:db8::1"));
    for (answers, name, target, count) in [
        (&v4, "NAS", "smb://192.0.2.99/", 2),
        (&v4, "NAS", "smb://192.0.2.1/", 1),
        (&v4, "WORKSTATION", "smb://192.0.2.1/", 1),
        (&both, "NAS", "smb://[2001:db8::1]/", 1),
        (&both, "NAS", "smb://192.0.2.1/", 1),
        (&both, "NAS", "smb://[2001:db8::99]/", 2),
        // Avahi proved the IPv4 address alone, and a shared display name proves nothing.
        (&v4, "nas", "smb://[2001:db8::1]/", 2),
        (&v4, "Other", "smb://[2001:db8::1]/", 2),
    ] {
        let mut rows = hosts(&line("x", name, target));
        rows.extend(avahi(answers, "_smb._tcp"));
        let rows = deduplicate(rows);
        assert_eq!(rows.len(), count, "{name} {target}: {rows:?}");
        assert!(uris(&rows).contains(&"smb://nas.local/"));
    }
}

#[test]
fn two_servers_gvfs_gives_one_display_name_both_stay() {
    let (named, bare) = ("smb://nas-a/", "smb://192.0.2.9/");
    for order in [[named, bare], [bare, named]] {
        let text: String = order.iter().map(|uri| line("x", "NAS", uri)).collect();
        assert_eq!(uris(&deduplicate(hosts(&text))), [bare, named]);
    }
}

#[test]
fn a_tailnet_peer_keeps_its_row_and_its_address_here() {
    let status = r#"{"BackendState":"Running","Peer":{"a":{"Online":true,"DNSName":"nas.tail.ts.net.","HostName":"nas"}}}"#;
    let mut rows = hosts(
        &(line("x", "nas", "sftp://nas.tail.ts.net/") + &line("y", "nas", "sftp://nas.local/")),
    );
    rows.extend(tailscale(status).unwrap());
    let rows = deduplicate(rows);
    assert_eq!(
        uris(&rows),
        ["sftp://nas.local/", "sftp://nas.tail.ts.net/"]
    );
    assert_eq!(rows[1].source, "tailscale");
}

#[test]
fn discovered_hosts_take_an_underscore_and_nothing_looser() {
    for host in [
        "my_nas.local",
        "synology_nas.local",
        "nas-1.local",
        "192.0.2.1",
    ] {
        assert!(valid_discovery_host(host), "{host}");
    }
    for host in [
        "", ".", ".nas", "nas.", "a..b", "a b", "a\tb", "a/b", "a@b", "-a", "a-", "a:1", "a\u{7}",
    ] {
        assert!(!valid_discovery_host(host), "{host:?}");
    }
}
