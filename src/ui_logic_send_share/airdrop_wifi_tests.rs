use super::*;
use std::cell::RefCell;

const HOME: &str = "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10";
const SECRETS: &str =
    "Error: Connection activation failed: Secrets were required, but not provided.\n";

fn home() -> Connection {
    Connection {
        uuid: HOME.into(),
        device: "wlp3s0".into(),
    }
}

fn ok(stdout: &str) -> Option<Ran> {
    Some(Ran {
        code: 0,
        stdout: stdout.into(),
        stderr: String::new(),
    })
}

fn refused() -> Option<Ran> {
    Some(Ran {
        code: 4,
        stdout: String::new(),
        stderr: SECRETS.into(),
    })
}

// NetworkManager as a script: each `show --active` takes the next answer, each `connection up` the next result.
struct Nm {
    shown: RefCell<Vec<&'static str>>,
    ups: RefCell<Vec<Option<Ran>>>,
    calls: RefCell<Vec<Vec<String>>>,
    slept: RefCell<Vec<Duration>>,
}

impl Nm {
    fn new(shown: &[&'static str], ups: Vec<Option<Ran>>) -> Self {
        Nm {
            shown: RefCell::new(shown.iter().rev().copied().collect()),
            ups: RefCell::new(ups.into_iter().rev().collect()),
            calls: RefCell::default(),
            slept: RefCell::default(),
        }
    }

    fn run(&self, argv: &[String]) -> Option<Ran> {
        self.calls.borrow_mut().push(argv.to_vec());
        if argv.iter().any(|arg| arg == "--active") {
            let shown = self.shown.borrow_mut().pop().unwrap_or("");
            return ok(shown);
        }
        self.ups.borrow_mut().pop().unwrap_or_else(refused)
    }

    fn restore(&self, noted: &[Connection]) -> Vec<(Connection, String)> {
        restore_with(noted, &mut |argv| self.run(argv), &mut |d| {
            self.slept.borrow_mut().push(d)
        })
    }

    fn ups(&self) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|argv| argv.iter().any(|a| a == "up"))
            .count()
    }
}

#[test]
fn only_activated_wifi_connections_on_a_device_are_noted() {
    let shown = concat!(
        "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10:802-11-wireless:wlp3s0:activated\n",
        "0e1c2b3a-4d5e-6f70-8192-a3b4c5d6e7f8:802-3-ethernet:enp3s0:activated\n",
        "f0e1d2c3-b4a5-4697-8879-6a5b4c3d2e1f:802-11-wireless::activated\n",
        "a1b2c3d4-e5f6-4789-abcd-ef0123456789:802-11-wireless:wlan1:activating\n",
    );
    let nm = Nm::new(&[shown], Vec::new());
    assert_eq!(note_with(&mut |argv| nm.run(argv)), [home()]);
    assert_eq!(
        nm.calls.borrow()[0],
        [
            "timeout",
            "--signal=KILL",
            "15",
            "nmcli",
            "-t",
            "-f",
            "UUID,TYPE,DEVICE,STATE",
            "connection",
            "show",
            "--active"
        ]
    );
}

#[test]
fn without_networkmanager_nothing_is_noted_or_given_back() {
    let missing = || {
        Some(Ran {
            code: 127,
            stdout: String::new(),
            stderr: "timeout: failed to run command 'nmcli': No such file or directory\n".into(),
        })
    };
    assert!(note_with(&mut |_| missing()).is_empty());
    let nm = Nm::new(&[], Vec::new());
    assert!(nm.restore(&[]).is_empty());
    assert!(nm.calls.borrow().is_empty(), "nothing noted asks nothing");
}

#[test]
fn a_connection_already_back_is_left_alone() {
    let nm = Nm::new(
        &["8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10:802-11-wireless:wlp3s0:activated\n"],
        Vec::new(),
    );
    assert!(nm.restore(&[home()]).is_empty());
    assert_eq!(nm.ups(), 0);
}

// B91: owlyd, as root, could not reconnect and owly's own restore never ran; Flea brings it up as the user.
#[test]
fn a_connection_left_down_is_brought_up_on_its_own_device() {
    let nm = Nm::new(&[""], vec![ok("Connection successfully activated")]);
    assert!(nm.restore(&[home()]).is_empty());
    let calls = nm.calls.borrow();
    assert_eq!(
        calls[1],
        [
            "timeout",
            "--signal=KILL",
            "15",
            "nmcli",
            "-w",
            "10",
            "connection",
            "up",
            "uuid",
            HOME,
            "ifname",
            "wlp3s0"
        ]
    );
    assert!(
        nm.slept.borrow().is_empty(),
        "a gone connection is not waited for"
    );
}

#[test]
fn a_connection_still_activating_gets_its_settle_time_first() {
    let busy = "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10:802-11-wireless:wlp3s0:activating\n";
    let done = "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10:802-11-wireless:wlp3s0:activated\n";
    let nm = Nm::new(&[busy, busy, done], Vec::new());
    assert!(nm.restore(&[home()]).is_empty());
    assert_eq!(nm.ups(), 0);
    assert_eq!(*nm.slept.borrow(), [POLL, POLL]);
    // One that never finishes is waited for a bounded time, then brought up.
    let nm = Nm::new(&[busy; 40], vec![ok("")]);
    assert!(nm.restore(&[home()]).is_empty());
    assert_eq!(nm.slept.borrow().len(), SETTLE_POLLS as usize);
    assert_eq!(nm.ups(), 1);
}

#[test]
fn a_refused_connection_is_tried_a_bounded_number_of_times_and_reported_with_nmclis_reason() {
    let nm = Nm::new(&[""], vec![refused(), refused(), refused(), ok("")]);
    assert_eq!(
        nm.restore(&[home()]),
        [(home(), SECRETS.trim().to_string())]
    );
    assert_eq!(nm.ups(), TRIES as usize);
    assert_eq!(*nm.slept.borrow(), [BETWEEN_TRIES, BETWEEN_TRIES]);
    // A later try that succeeds clears the earlier reasons.
    let nm = Nm::new(&[""], vec![refused(), ok("")]);
    assert!(nm.restore(&[home()]).is_empty());
    assert_eq!(nm.ups(), 2);
}

#[test]
fn reasons_name_what_nmcli_said_or_how_it_ended() {
    assert_eq!(reason(None), "nmcli did not run");
    let killed = Ran {
        code: 137,
        ..Ran::default()
    };
    assert_eq!(reason(Some(&killed)), "nmcli exited 137");
}

// NetworkManager as a script: `show --active` prints its state file, `connection up` fails while fail-up counts down.
const STANDIN: &str = r#"#!/bin/sh
S=${0%/*}
echo "$*" >> "$S/calls"
case "$*" in
*"connection show --active") cat "$S/active" ;;
*"connection up uuid "*)
    left=$(cat "$S/fail-up")
    if [ "$left" -gt 0 ]; then
        echo $((left - 1)) > "$S/fail-up"
        echo "Error: Connection activation failed: Secrets were required, but not provided." >&2
        exit 4
    fi
    echo "$6:802-11-wireless:$8:activated" > "$S/active" ;;
*) exit 2 ;;
esac
"#;

// Flea's own process path, bounded by coreutils timeout, against the stand-in in a marked sandbox.
#[test]
fn the_real_calls_note_and_bring_back_wifi_through_a_networkmanager_standin() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::backend::testdir::TestDir::new("airdrop-wifi");
    let at = |name: &str| dir.path().join(name);
    std::fs::write(at("nmcli"), STANDIN).unwrap();
    std::fs::set_permissions(at("nmcli"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        at("active"),
        format!("{HOME}:802-11-wireless:wlp3s0:activated\n"),
    )
    .unwrap();
    std::fs::write(at("fail-up"), "1\n").unwrap();
    let standin = at("nmcli").to_string_lossy().into_owned();
    let mut real = |argv: &[String]| {
        assert_eq!(argv[3], "nmcli");
        let mut argv = argv.to_vec();
        argv[3] = standin.clone();
        call(&argv)
    };
    let noted = note_with(&mut real);
    assert_eq!(noted, [home()]);
    // The lease took the station, and owlyd and owly left it down.
    std::fs::write(at("active"), "").unwrap();
    assert!(restore_with(&noted, &mut real, &mut |_| {}).is_empty());
    let active = std::fs::read_to_string(at("active")).unwrap();
    assert_eq!(active, format!("{HOME}:802-11-wireless:wlp3s0:activated\n"));
    let calls = std::fs::read_to_string(at("calls")).unwrap();
    let ups = calls
        .lines()
        .filter(|l| l.contains("connection up"))
        .count();
    assert_eq!(
        ups, 2,
        "one refused try, then the one that brought it back:\n{calls}"
    );
    // Refused every time: the reason nmcli gave comes back for the log, and the handback says Wi-Fi stayed down.
    std::fs::write(at("active"), "").unwrap();
    std::fs::write(at("fail-up"), "9\n").unwrap();
    assert_eq!(
        restore_with(&noted, &mut real, &mut |_| {}),
        [(home(), SECRETS.trim().to_string())]
    );
}

// owly 0.4.3's line as Flea's pipe carries it (owly-cli wifi.rs:81), with its colour codes, and without them.
#[test]
fn owlys_restore_warning_names_the_connection_it_left_down() {
    let coloured = format!(
        "\u{1b}[2m2026-11-15T16:48:34.112476Z\u{1b}[0m \u{1b}[33m WARN\u{1b}[0m \u{1b}[2mowly::wifi\u{1b}[0m\u{1b}[2m:\u{1b}[0m {HOME} didn't come back up on wlp3s0"
    );
    assert_eq!(warned(&coloured), Some(home()));
    let plain = format!(
        "2026-11-15T16:48:34.112476Z  WARN owly::wifi: {HOME} didn't come back up on wlp3s0"
    );
    assert_eq!(warned(&plain), Some(home()));
    for other in [
        "owly: the radio went down: expired".to_string(),
        format!("2026-11-15T16:48:34Z  INFO owly::wifi: {HOME} didn't come back up on wlp3s0"),
        format!("2026-11-15T16:48:34Z  WARN owly::wifi: {HOME} came back up on wlp3s0"),
        "2026-11-15T16:48:34Z  WARN owly::wifi:  didn't come back up on wlp3s0".to_string(),
    ] {
        assert_eq!(warned(&other), None, "{other}");
    }
}

#[test]
fn the_lost_wifi_card_is_one_normal_notification_with_no_action() {
    let argv = lost_argv("Wi-Fi did not reconnect.");
    assert_eq!(
        argv,
        [
            "timeout",
            "--signal=KILL",
            "10",
            "notify-send",
            "--app-name=Flea",
            "--urgency=normal",
            "--expire-time=30000",
            "--icon=com.thisisgm.flea",
            "--print-id",
            "--",
            "AirDrop",
            "Wi-Fi did not reconnect.",
        ]
    );
    assert!(!argv.iter().any(|arg| arg.starts_with("--action")));
}

#[test]
fn a_cut_before_the_first_poll_runs_nothing_and_owes_every_connection() {
    let nm = Nm::new(&[], vec![]);
    let failed = restore_until(
        &[home()],
        &mut |argv| nm.run(argv),
        &mut |_| {},
        &mut || true,
    );
    assert_eq!(failed, [(home(), CUT_SHORT.to_string())]);
    assert!(nm.calls.borrow().is_empty());
}

#[test]
fn a_carried_connection_round_trips_and_merges_once_ahead_of_the_new_note() {
    let other = Connection {
        uuid: "0e1c2b3a-4d5e-6f70-8192-a3b4c5d6e7f8".into(),
        device: "wlan1".into(),
    };
    let text = carry_text(&[home(), other.clone()]);
    assert_eq!(text, format!("{HOME} wlp3s0\n{} wlan1\n", other.uuid));
    assert_eq!(
        carried(&format!("{text}\nbroken\n one-word\n")),
        [home(), other.clone()]
    );
    assert_eq!(
        merge(vec![home()], vec![other.clone(), home()]),
        [home(), other]
    );
}

// Receiving On during a failed restore carries the first lease's Wi-Fi into the next lease.
#[test]
fn on_during_a_failing_give_back_carries_the_first_leases_wifi_into_the_next() {
    use std::os::unix::fs::PermissionsExt;
    let dir = crate::backend::testdir::TestDir::new("airdrop-wifi-carry");
    let at = |name: &str| dir.path().join(name);
    std::fs::write(at("nmcli"), STANDIN).unwrap();
    std::fs::set_permissions(at("nmcli"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let up_line = format!("{HOME}:802-11-wireless:wlp3s0:activated\n");
    std::fs::write(at("active"), &up_line).unwrap();
    std::fs::write(at("fail-up"), "9\n").unwrap();
    let standin = at("nmcli").to_string_lossy().into_owned();
    let ups = std::cell::Cell::new(0);
    let mut real = |argv: &[String]| {
        let mut argv = argv.to_vec();
        argv[3] = standin.clone();
        ups.set(ups.get() + usize::from(argv.iter().any(|a| a == "up")));
        call(&argv)
    };
    let first = note_with(&mut real);
    std::fs::write(at("active"), "").unwrap();
    // The first try is refused, then the user's On cuts the rest short.
    let owed = restore_until(&first, &mut real, &mut |_| {}, &mut || ups.get() >= 1);
    assert_eq!(owed, [(home(), CUT_SHORT.to_string())]);
    assert_eq!(ups.get(), 1, "no try after the cut");
    let carry = carry_text(&owed.into_iter().map(|(c, _)| c).collect::<Vec<_>>());
    // The new lease finds Wi-Fi down, notes nothing of its own, and still owes the first lease's connection.
    let second = merge(carried(&carry), note_with(&mut real));
    std::fs::write(at("fail-up"), "0\n").unwrap();
    assert!(restore_with(&second, &mut real, &mut |_| {}).is_empty());
    assert_eq!(std::fs::read_to_string(at("active")).unwrap(), up_line);
}
