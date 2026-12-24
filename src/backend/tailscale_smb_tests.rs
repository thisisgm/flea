// Opening a machine that shares over SMB with SSH switched off.
use super::tests::{node, plugin, HEAD, LIMIT};
use super::*;
use crate::backend::testdir::TestDir;
use std::os::fd::AsRawFd;

#[test]
fn opening_a_machine_finds_out_whether_it_shares_over_smb_alone() {
    let dir = TestDir::new("tailnet-smb-alone");
    let bin = dir.dir("bin");
    let peers = [
        node("a", "nas", "linux", true, ""),
        node("bb", "tower", "windows", true, ""),
        node("ccc", "asleep", "linux", false, ""),
    ]
    .join(",");
    let status = dir.file("status.json", &format!("{{{HEAD},\"Peer\":{{{peers}}}}}"));
    let script = format!("#!/bin/sh\nexec /bin/cat '{}'\n", status.display());
    dir.script("bin/tailscale", &script);
    let ask = |settings: &str, opening: Option<&str>, listening: &[(&str, u16)]| {
        let knocks = std::cell::RefCell::new(Vec::new());
        let knock = |ip: &str, port: u16, _: Duration| {
            knocks.borrow_mut().push((ip.to_owned(), port));
            listening.contains(&(ip, port))
        };
        let message = answer_in(&plugin(settings), opening, &knock, Some(&bin), LIMIT).message;
        let alone = message.get("smbAlone").and_then(Json::as_str);
        (alone.map(str::to_owned), knocks.take())
    };
    let v4 = "100.64.0.1";
    let v6 = "fd7a:115c:a1e0::1";
    let nas4 = |port| (v4.to_owned(), port);
    let nas6 = |port| (v6.to_owned(), port);
    let req = flea::jsondoc::parse(r#"{"op":"section","opening":"na"}"#).unwrap();
    assert_eq!(opening(&req), Some("na"));
    assert_eq!(opening(&flea::jsondoc::parse(r#"{"op":"section"}"#).unwrap()), None);
    assert_eq!(opening(&flea::jsondoc::parse(r#"{"op":"section","opening":7}"#).unwrap()), None);
    let smb_only = ask("", opening(&req), &[(v4, SMB)]);
    assert_eq!(
        smb_only,
        (Some("na".into()), vec![nas4(SSH), nas6(SSH), nas4(SMB)])
    );
    // SSH on IPv6 still reaches SFTP via MagicDNS, even when SMB listens on IPv4.
    let ipv6_ssh = ask("", Some("na"), &[(v6, SSH), (v4, SMB)]);
    assert_eq!(ipv6_ssh, (None, vec![nas4(SSH), nas6(SSH)]));
    // SMB listening only on IPv6 still opens over SMB when neither address serves SSH.
    let ipv6_smb = ask("", Some("na"), &[(v6, SMB)]);
    assert_eq!(
        ipv6_smb,
        (
            Some("na".into()),
            vec![nas4(SSH), nas6(SSH), nas4(SMB), nas6(SMB)]
        )
    );
    // SSH answers on IPv4, so SFTP opens it as before and neither IPv6 nor SMB is tried.
    assert_eq!(
        ask("", Some("na"), &[(v4, SSH), (v4, SMB)]),
        (None, vec![nas4(SSH)])
    );
    // Neither answers: SFTP stays, and its own error is the one shown.
    assert_eq!(ask("", Some("na"), &[]).0, None);
    for (settings, opening) in [
        ("", None),
        ("", Some("nbb")),
        ("", Some("gone")),
        (r#""showOffline":true"#, Some("nccc")),
        (r#""protocol":"sftp""#, Some("na")),
        (r#""protocol":"smb""#, Some("na")),
    ] {
        let quiet = ask(settings, opening, &[(v4, SMB)]);
        assert_eq!(quiet, (None, vec![]), "{settings} {opening:?}");
    }
}

#[test]
fn a_knock_tells_a_listening_port_from_a_closed_one() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(knock("127.0.0.1", port, KNOCK));
    // Checked while the port is still listening so a zero timeout or non-IP host cannot pass by accident.
    assert!(!knock("127.0.0.1", port, Duration::ZERO) && !knock("localhost", port, KNOCK));
    // Shutdown stops listening through every descriptor, including one a concurrent fork inherited.
    // SAFETY: `listener` owns a live bound socket descriptor for the duration of this call.
    assert_eq!(
        unsafe { libc::shutdown(listener.as_raw_fd(), libc::SHUT_RDWR) },
        0
    );
    drop(listener);
    assert!(!knock("127.0.0.1", port, KNOCK));
}
