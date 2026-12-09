use super::*;
use crate::backend::testdir::TestDir;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};

#[test]
fn discovery_filters_local_interfaces_and_uses_a_concrete_port_when_default_is_held() {
    let dir = TestDir::new("localsend-discover");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
[ ! -t 0 ] && [ ! -t 1 ] && [ ! -t 2 ] || exit 5
[ "$#" = 7 ] && [ "$1" = --port ] && [ "$3" = send ] && [ "$4" = --to ] || exit 6
[ "$2" -gt 0 ] && [ "$2" -ne 53317 ] || exit 7
[ "$6" = --text ] && [ "$7" = x ] || exit 8
printf '\033[38;5;14mD\033[39m %s\r\n' "Twin (192.0.2.12)"
printf 'D %s\r\n' "Twin (192.0.2.11)" "Twin (192.0.2.11)" "GUI (127.0.0.2)" "GUI (::1)" "GUI (::ffff:127.0.0.3)" "Interface (192.0.2.10)" "Interface (fe80::42%eth0)" "Offline (192.0.2.13): Announced itself, but could not be reached (192.0.2.13)"
exec sleep 20
"#,
    );
    let _held =
        TcpListener::bind(("0.0.0.0", DEFAULT_PORT)).expect("reserve LocalSend's default port");
    let local = ["192.0.2.10".parse().unwrap(), "fe80::42".parse().unwrap()].into();
    let devices =
        discovery::discover(cli.to_str().unwrap(), &local, Duration::from_secs(4)).unwrap();
    assert_eq!(devices.code, "");
    assert_eq!(
        devices.devices,
        vec![
            ("192.0.2.11".parse().unwrap(), "Twin".into()),
            ("192.0.2.12".parse().unwrap(), "Twin".into()),
        ]
    );
    let only_self = dir.script(
        "only-self",
        "#!/bin/sh
printf '%s\n' 'D Local GUI (127.0.0.2)'
printf '%s\n' 'Error: Destination alias was not discovered' >&2
exit 1
",
    );
    let app_open = discovery::discover(only_self.to_str().unwrap(), &local, SEND_LIMIT).unwrap();
    assert_eq!(app_open.code, "appOpen");
    assert!(app_open.devices.is_empty());
    let broken = dir.script(
        "old-cli",
        "#!/bin/sh
printf '%s\n' 'error: unexpected argument --to' >&2
exit 2
",
    );
    let old = discovery::discover(broken.to_str().unwrap(), &local, SEND_LIMIT).unwrap();
    assert_eq!(old.code, "failed");
    assert!(old.reason.contains("unexpected argument"));

    drop(_held);
    let empty = discovery::discover(only_self.to_str().unwrap(), &local, SEND_LIMIT).unwrap();
    assert_eq!(empty.code, "noPeers");
}

#[test]
fn binds_use_the_default_then_retry_once_on_a_race() {
    let dir = TestDir::new("localsend-bind-race");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
log="$0.calls"
if [ "$1" = --port ]; then port="$2"; else port="$LOCALSEND_PORT"; fi
printf '%s\n' "$port" >> "$log"
if [ "$(wc -l < "$log")" = 1 ]; then
    printf '%s\n' 'Error: Address in use (os error 98)' >&2
    exit 1
fi
printf '%s\n' 'D Device (192.0.2.7)'
exit 1
"#,
    );
    let result = discovery::discover(cli.to_str().unwrap(), &HashSet::new(), SEND_LIMIT).unwrap();
    let log = std::fs::read_to_string(dir.join("localsend-cli.calls")).unwrap();
    let ports: Vec<_> = log
        .lines()
        .map(|port| port.parse::<u16>().unwrap())
        .collect();
    assert_eq!(ports.len(), 2);
    assert!(port_held("Address already in use (os error 98)"));
    assert_ne!(ports[1], 0);
    assert_ne!(ports[1], DEFAULT_PORT);
    assert_eq!(result.devices.len(), 1);
}

#[test]
fn interface_enumeration_includes_the_loopback_interface() {
    let ips = interfaces::local_ips().unwrap();
    assert!(ips.contains(&IpAddr::V4(Ipv4Addr::LOCALHOST)));
}

#[test]
fn sends_use_the_ip_and_separator_and_leave_exit_status_in_charge() {
    let dir = TestDir::new("localsend-send");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
[ ! -t 0 ] && [ ! -t 1 ] && [ ! -t 2 ] || exit 5
if [ "$1" = --port ]; then [ "$2" -gt 0 ] || exit 6; shift 2; fi
[ "$1" = send ] && [ "$2" = --to ] && [ "$4" = -- ] || exit 6
case "$3:$5" in
  192.0.2.7:-accepted|fe80::42:-accepted|Twin:-accepted) exit 0 ;;
  192.0.2.7:-declined) printf '%s\n' 'S Renamed device: Declined'; exit 1 ;;
  192.0.2.7:-failed) printf '%s\n' 'S Renamed device: Sent 1 file'; exit 1 ;;
esac
exit 7
"#,
    );
    let run = |address, path: &str| {
        drive(
            cli.to_str().unwrap(),
            "Twin",
            address,
            &[path.into()],
            SEND_LIMIT,
            &AtomicBool::new(false),
        )
    };
    assert_eq!(run("192.0.2.7", "-accepted"), Ok(()));
    assert_eq!(run("fe80::42%eth0", "-accepted"), Ok(()));
    assert_eq!(run("", "-accepted"), Ok(()));
    assert_eq!(
        run("192.0.2.7", "-declined").unwrap_err(),
        "Twin declined the transfer."
    );
    assert_eq!(
        run("192.0.2.7", "-failed").unwrap_err(),
        "LocalSend stopped before sending to Twin."
    );
}

#[test]
fn cancellation_interrupts_the_cli_and_reaps_it() {
    let dir = TestDir::new("localsend-cancel");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
trap ': > "$0.interrupted"; exit 130' INT
echo "$$" > "$0.pid"
while :; do sleep 1; done
"#,
    );
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let send = scope.spawn(|| {
            drive(
                cli.to_str().unwrap(),
                "Peer",
                "",
                &["file".into()],
                Duration::from_secs(5),
                &cancel,
            )
        });
        let marker = dir.join("localsend-cli.pid");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !marker.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(send.join().unwrap().unwrap_err(), CANCELLED);
        let pid = std::fs::read_to_string(marker).unwrap();
        assert!(dir.join("localsend-cli.interrupted").exists());
        assert!(!std::path::Path::new(&format!("/proc/{}", pid.trim())).exists());
    });
}

#[test]
fn a_folder_is_refused_before_a_cli_starts() {
    let dir = TestDir::new("localsend-folder");
    let folder = dir.dir("Holiday photos");
    let error = drive(
        "/nonexistent",
        "Twin",
        "",
        &[folder.to_string_lossy().into_owned()],
        SEND_LIMIT,
        &AtomicBool::new(false),
    );
    assert_eq!(
        error.unwrap_err(),
        "Holiday photos is a folder, and LocalSend sends only files."
    );
}

#[test]
fn first_nonzero_progress_switches_from_accept_to_stall() {
    let mut watch = Watch::default();
    let passed = Instant::now();
    watch.see("0 B / 30 MB");
    assert!(watch
        .late("Twin", passed)
        .unwrap()
        .contains("did not accept"));
    watch.see("4 MB / 30 MB");
    assert_eq!(watch.late("Twin", passed), None);
    watch.moved.as_mut().unwrap().1 -= STALL;
    watch.see("4 MB / 29 MB");
    assert!(watch
        .late("Twin", passed)
        .unwrap()
        .contains("stopped receiving"));
    watch.see("12 MB / 30 MB");
    assert_eq!(watch.late("Twin", passed), None);
}

#[test]
fn refusals_are_drained_and_explain_cli_failures() {
    let dir = TestDir::new("localsend-refusal");
    let cli = dir.script(
        "localsend-cli",
        "#!/bin/sh
printf '%s' 'error: unexpected argument --to' >&2
exit 2
",
    );
    let result = drive(
        cli.to_str().unwrap(),
        "Twin",
        "",
        &["file".into()],
        SEND_LIMIT,
        &AtomicBool::new(false),
    );
    assert_eq!(
        result.unwrap_err(),
        "LocalSend could not start: unexpected argument --to."
    );
    assert_eq!(
        send_error(
            "Twin",
            None,
            Some("Failed to upload: bad response for url (https://example.invalid/?token=secret)")
        ),
        "LocalSend could not send to Twin: Failed to upload: bad response."
    );
}

#[test]
fn an_absent_legacy_alias_gets_another_scan_but_a_missing_ip_returns_its_error() {
    let dir = TestDir::new("localsend-pending-alias");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
if [ "$1" = --port ]; then shift 2; fi
if [ "$3" = "Twin" ]; then
    if [ -f "$0.looked" ]; then exit 0; fi
    : > "$0.looked"
fi
printf '%s\n' 'Error: Destination device was not discovered' >&2
exit 1
"#,
    );
    let send = |address| {
        drive(
            cli.to_str().unwrap(),
            "Twin",
            address,
            &["file".into()],
            Duration::from_secs(3),
            &AtomicBool::new(false),
        )
    };
    assert_eq!(
        send("192.0.2.7").unwrap_err(),
        "Twin is not answering on this network any more."
    );
    assert!(!dir.join("localsend-cli.looked").exists());
    assert_eq!(send(""), Ok(()));
}
