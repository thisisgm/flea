use super::*;
use crate::backend::testdir::TestDir;
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr};

fn drive(
    program: &str,
    name: &str,
    address: &str,
    paths: &[String],
    limit: Duration,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let default_port = ephemeral(DEFAULT_PORT).unwrap();
    super::drive(program, default_port, name, address, paths, limit, cancel)
}

#[test]
fn discovery_filters_local_interfaces_and_uses_a_concrete_port_when_default_is_held() {
    let dir = TestDir::new("localsend-discover");
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
[ ! -t 0 ] && [ ! -t 1 ] && [ ! -t 2 ] || exit 5
[ "$#" = 7 ] && [ "$1" = --port ] && [ "$3" = send ] && [ "$4" = --to ] || exit 6
[ "$2" -gt 0 ] && [ "$2" -ne "$LOCALSEND_PORT" ] || exit 7
[ "$6" = --text ] && [ "$7" = x ] || exit 8
printf '\033[38;5;14mD\033[39m %s\r\n' "Twin (192.0.2.12)"
printf 'D %s\r\n' "Twin (192.0.2.11)" "Twin (192.0.2.11)" "GUI (127.0.0.2)" "GUI (::1)" "GUI (::ffff:127.0.0.3)" "Interface (192.0.2.10)" "Interface (fe80::42%eth0)" "Offline (192.0.2.13): Announced itself, but could not be reached (192.0.2.13)"
exec sleep 20
"#,
    );
    let held = TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let test_default_port = held.local_addr().unwrap().port();
    let local = ["192.0.2.10".parse().unwrap(), "fe80::42".parse().unwrap()].into();
    let discover = |program: &std::path::Path| {
        discovery::discover(
            program.to_str().unwrap(),
            test_default_port,
            &local,
            Duration::from_secs(4),
        )
        .unwrap()
    };
    let devices = discover(&cli);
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
    let app_open = discover(&only_self);
    assert_eq!(app_open.code, "appOpen");
    assert!(app_open.devices.is_empty());
    let broken = dir.script(
        "old-cli",
        "#!/bin/sh
printf '%s\n' called >> \"$0.calls\"
printf '%s\n' 'error: unexpected argument --to' >&2
exit 2
",
    );
    let old = discover(&broken);
    assert_eq!(old.code, "failed");
    assert!(old.reason.contains("unexpected argument"));
    assert_eq!(
        std::fs::read_to_string(dir.join("old-cli.calls")).unwrap(),
        "called\n"
    );

    drop(held);
    let empty = discover(&only_self);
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
    [ "$1" = send ] || exit 5
    printf '%s\n' 'Error: Address in use (os error 98)' >&2
    exit 1
fi
[ "$1" = --port ] || exit 6
printf '%s\n' 'D Device (192.0.2.7)'
exit 1
"#,
    );
    let test_default_port = ephemeral(DEFAULT_PORT).unwrap();
    let result = discovery::discover(
        cli.to_str().unwrap(),
        test_default_port,
        &HashSet::new(),
        SEND_LIMIT,
    )
    .unwrap();
    let log = std::fs::read_to_string(dir.join("localsend-cli.calls")).unwrap();
    let ports: Vec<_> = log
        .lines()
        .map(|port| port.parse::<u16>().unwrap())
        .collect();
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0], test_default_port);
    assert!(port_held("Address already in use (os error 98)"));
    assert_ne!(ports[1], 0);
    assert_ne!(ports[1], test_default_port);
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
    let (_, moved_at) = watch.moved.as_mut().unwrap();
    *moved_at = moved_at
        .checked_sub(STALL)
        .expect("a past progress timestamp");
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
        r#"#!/bin/sh
parent=$$
(
    while read -r pid comm state rest < "/proc/$parent/stat" && [ "$state" != Z ]; do
        sleep 0.01
    done
    printf '%s' 'error: unexpected argument --to' >&2
) &
exit 2
"#,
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
printf '%s\n' "$3" >> "$0.calls"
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
    let calls = || std::fs::read_to_string(dir.join("localsend-cli.calls")).unwrap();
    assert_eq!(calls(), "192.0.2.7\n");
    assert_eq!(send(""), Ok(()));
    assert_eq!(calls(), "192.0.2.7\nTwin\nTwin\n");
}

#[test]
fn colon_aliases_keep_free_text_failures_intact() {
    let dir = TestDir::new("localsend-colon-alias");
    let cli = dir.script(
        "localsend-cli",
        "#!/bin/sh\nprintf '%s\\n' 'S GM: laptop: Failed to upload: x'\nexit 1\n",
    );
    assert_eq!(
        drive(
            cli.to_str().unwrap(),
            "GM: laptop",
            "192.0.2.7",
            &["file".into()],
            SEND_LIMIT,
            &AtomicBool::new(false),
        ),
        Err("LocalSend could not send to GM: laptop: Failed to upload: x.".into())
    );
}

#[test]
fn renamed_colon_alias_decline() {
    let line = "S GM: laptop: Declined";
    assert_eq!(transfer(line, "GM"), Some(("Declined", false)));
}

#[test]
fn renamed_colon_alias_pin_required() {
    let line = "S GM: laptop: PIN required";
    assert_eq!(transfer(line, "GM"), Some(("PIN required", false)));
}

#[test]
fn colon_aliases_keep_known_terminal_events_and_progress() {
    for (line, expected) in [
        ("S GM: laptop: Declined", "Twin declined the transfer."),
        (
            "S GM: laptop: Blocked by another session",
            "Twin is busy with another transfer. Try again when it ends.",
        ),
        (
            "S GM: laptop: PIN required (not supported by the CLI)",
            "Twin requires a PIN, which LocalSend CLI does not support.",
        ),
    ] {
        let (event, moving) = transfer(line, "Twin").unwrap();
        assert!(!moving);
        assert_eq!(send_error("Twin", None, Some(event)), expected);
    }
    assert_eq!(
        transfer(
            "S GM: laptop [##--] 12.5 MB / 209.7 MB [ETA: 5s]",
            "GM: laptop"
        ),
        Some(("12.5 MB / 209.7 MB", true))
    );
    assert_eq!(
        transfer("S Twin: Failed to upload: bad response", "Old name"),
        Some(("Failed to upload: bad response", false))
    );
    assert_eq!(
        transfer("S GM: laptop: Failed to upload: x", "GM: laptop"),
        Some(("Failed to upload: x", false))
    );
    assert_eq!(
        transfer("S GM: laptop: Declined", "GM: laptop"),
        Some(("Declined", false))
    );
    assert_eq!(
        send_error(
            "Twin",
            Some("Destination Twin is ambiguous (two devices)"),
            None
        ),
        "More than one device is named Twin."
    );
}
