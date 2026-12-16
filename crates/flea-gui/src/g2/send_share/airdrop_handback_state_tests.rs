use super::*;
use crate::g2::send_share::airdrop::{Act, AirDrop, Proc, Radio};
use crate::g2::send_share::airdrop_pids::{self, Pids};
use crate::g2::send_share::airdrop_shared::Seen;
use crate::g2::send_share::seams::Wire;
use flea::i18n::{I18n, Paths};
use flea::ui_logic_send_share::airdrop::{Readiness, RADIO_EXPIRED};
use std::fs::TryLockError;

const UP: &str = "awdl0 is up: fe80::1%awdl0 (02:00:00:00:00:01). Ctrl-C takes it down.";
const PEER: &str = r#"d2f90f454d2e "Jane's iPhone" ([fe80::8408:4ff:fe8a:2bf4%4]:8770)"#;

struct ClosedWire;

impl Wire for ClosedWire {
    fn send(&self, _: String) -> bool {
        panic!("a stale peer must not be sent to");
    }
}

#[test]
fn owlys_nonzero_exit_reports_one_failure_before_the_handback_ends() {
    let fixture = Fixture::new();
    let i18n = I18n::load(Paths {
        omarchy: fixture.path("omarchy"),
        language_file: fixture.path("language"),
        catalogs: Vec::new(),
    });
    let seen = Seen::default();
    let failure = i18n.tr("send.providers.airdrop_radio_failed");

    for radio in [Radio::Starting, Radio::On] {
        let mut air = AirDrop::default();
        air.facts("owly");
        air.adapter.readiness = Readiness::Ready;
        let Act::Start(Proc::Radio, generation, _) = air.turn_on("/downloads", &i18n, &seen)[0]
        else {
            panic!("expected radio start");
        };
        if radio == Radio::On {
            air.line(Proc::Radio, generation, UP, 0, &i18n);
        }
        assert_eq!(air.radio, radio);
        assert_eq!(
            air.line(Proc::Radio, generation, "flea: owly exited 3", 0, &i18n),
            [
                Act::Say(failure.clone(), true),
                Act::Stop(Proc::Receive),
                Act::Stop(Proc::Browse),
                Act::Refresh,
            ]
        );
        assert!(air.ended(Proc::Radio, generation, 3, 0, &i18n).is_empty());
    }
}

#[test]
fn owlys_exit_disables_sending_while_the_handback_stays_live_and_cuttable() {
    for cut in [false, true] {
        check_exit_during_handback(cut);
    }
}

fn check_exit_during_handback(cut: bool) {
    let fixture = Fixture::new();
    fixture.executable(
        "owly",
        &format!(
            r#"#!/bin/sh
printf '%s\n' '{UP}' >&2
: > "$FLEA_TEST_HANDBACK_ROOT/active"
: > "$FLEA_TEST_HANDBACK_ROOT/radio-started"
printf '%s\n' '{RADIO_EXPIRED}' >&2
exit 3
"#
        ),
    );
    let i18n = I18n::load(Paths {
        omarchy: fixture.path("omarchy"),
        language_file: fixture.path("language"),
        catalogs: Vec::new(),
    });
    let seen = Seen::default();
    let mut air = AirDrop::default();
    air.facts("owly");
    air.adapter.readiness = Readiness::Ready;
    air.menu_opened(0, &seen);
    let Act::Start(Proc::Radio, generation, _) = air.turn_on("/downloads", &i18n, &seen)[0] else {
        panic!("expected radio start");
    };
    let mut handback = fixture
        .command("original", Some(&fixture.0))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pids = Pids::default();
    let run = pids.claim(Proc::Radio, generation);
    airdrop_pids::takes_cut(&run);
    airdrop_pids::started(&run, handback.id());
    let (send_line, lines) = std::sync::mpsc::channel();
    let stderr = handback.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            if send_line.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let line = || lines.recv_timeout(recovery::POLL_TIMEOUT).unwrap();
    let acts = air.line(Proc::Radio, generation, &line(), 0, &i18n);
    assert_eq!(air.radio, Radio::On);
    let browse = acts
        .iter()
        .find_map(|act| match act {
            Act::Start(Proc::Browse, browse, _) => Some(*browse),
            _ => None,
        })
        .unwrap();
    air.line(Proc::Browse, browse, PEER, 0, &i18n);
    let peer = air.devices()[0].0.id.clone();
    assert_eq!(line(), RADIO_EXPIRED);
    air.line(Proc::Radio, generation, RADIO_EXPIRED, 0, &i18n);

    assert!(fixture.wait_for("give-back-started", Duration::ZERO));
    let exit = line();
    assert_eq!(exit, format!("{OWLY_EXITED}3"));
    assert_eq!(
        air.line(Proc::Radio, generation, &exit, 0, &i18n),
        [
            Act::Stop(Proc::Receive),
            Act::Stop(Proc::Browse),
            Act::Refresh
        ]
    );
    assert_eq!(air.radio, Radio::Off);
    assert!(!air.page("/downloads", "test").receiving);
    assert!(air.devices().is_empty());
    assert!(air.line(Proc::Browse, browse, PEER, 0, &i18n).is_empty());
    assert!(matches!(
        air.send(&ClosedWire, &peer, &["/file".into()], &i18n)
            .as_slice(),
        [Act::Say(_, true)]
    ));
    assert!(handback.try_wait().unwrap().is_none());
    let lock = File::open(fixture.path(HANDBACK_LOCK)).unwrap();
    assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
    assert_eq!(fs::read_to_string(fixture.path("active")).unwrap(), "");

    let cut_observed = if cut {
        let acts = air.turn_on("/downloads", &i18n, &seen);
        assert_eq!(acts, [Act::CutShort, Act::Refresh]);
        pids.cut_short();
        fixture.wait_for("cut-observed", Duration::ZERO)
    } else {
        true
    };
    fs::write(fixture.path("continue-give-back"), "").unwrap();
    let code = handback.wait().unwrap().code().unwrap();
    reader.join().unwrap();
    airdrop_pids::reaped(&run);
    pids.ended(Proc::Radio, generation);
    assert!(cut_observed, "handback did not observe SIGUSR1");
    assert_eq!(code, 3);
    let acts = air.ended(Proc::Radio, generation, code, 0, &i18n);
    if cut {
        assert!(matches!(acts[0], Act::Start(Proc::Radio, ..)));
        assert!(fixture.path(CARRY_FILE).is_file());
        assert!(fixture.run("next", Some(&fixture.0)).status.success());
    } else {
        assert!(acts.is_empty());
    }
    drain_recovery(&mut handback);
    lock.try_lock().unwrap();
    fixture.assert_restored();
    assert_eq!(
        fixture.up_modes(),
        if cut { "next\n" } else { "original\n" }
    );
    assert!(!fixture.path(CARRY_FILE).exists());
}
