use super::*;
use crate::radio::brcm::iovar::fake::Fake;

#[tokio::test]
async fn startup_recovery_releases_the_lock_for_native_activation() {
    let root = tempfile::tempdir().unwrap();
    let run = RunDir::new(root.path());
    let mut radio = Unified::new(run.clone()).unwrap();
    radio.recover().await.unwrap();
    let journal = Journal::open(&run).expect("native activation can lock the recovered journal");
    assert!(journal.is_empty());
}

#[test]
fn only_awdl_started_here_counts_as_this_sessions() {
    let root = tempfile::tempdir().unwrap();
    let mut journal = Journal::open(&RunDir::new(root.path())).unwrap();
    journal
        .record(Step::NativeFlags { index: 9, flags: 0 })
        .unwrap();
    assert!(!started_awdl(journal.steps(), 9));
    journal.record(Step::NativeAwdl { index: 9 }).unwrap();
    assert!(started_awdl(journal.steps(), 9));
    // As a later start sees it, with the lock held or not.
    let left = Journal::left(&RunDir::new(root.path()));
    assert!(started_awdl(&left, 9));
    // The interface that came after it is another's.
    assert!(!started_awdl(&left, 10));
    let made = |index| Step::NativeInterface {
        station: "wlan0".into(),
        index,
    };
    assert!(started_awdl(&[made(Some(9))], 9));
    assert!(!started_awdl(&[made(Some(9))], 10) && !started_awdl(&[made(None)], 9));
}

const PEER: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 9]);
const OWN: MacAddr = MacAddr([0x86, 8, 4, 0x8a, 0x2b, 0xf4]);

/// Runs `start_awdl` after `before`, the steps the bring-up has recorded.
fn started(mut firmware: Fake, before: &[Step]) -> Journal {
    let root = tempfile::tempdir().unwrap();
    let mut journal = Journal::open(&RunDir::new(root.path())).unwrap();
    for step in before {
        journal.record(step.clone()).unwrap();
    }
    start_awdl(&mut firmware, &mut journal, 9).unwrap();
    journal
}

#[test]
fn a_shared_radio_that_will_not_say_it_is_on_is_never_claimed_or_reset() {
    for broken in [vec![], vec![wire::AWDL, wire::AWDL_CONFIG]] {
        // Someone else's: running, with one peer registered.
        let firmware = Fake::default();
        firmware.with(|state| {
            state.awdl = 1;
            state.registered = vec![PEER];
            state.unreadable = vec![wire::AWDL];
            state.broken = broken;
        });
        let flags = [Step::NativeFlags { index: 9, flags: 0 }];
        let journal = started(firmware.clone(), &flags);
        // The undo has only the flags to put back, so AWDL stays on.
        assert_eq!(journal.steps(), flags);
        let mut peers = Peers::new(firmware.clone(), OWN, started_awdl(journal.steps(), 9));
        for _ in 0..20 {
            peers.poll().unwrap();
        }
        drop(peers);
        firmware.with(|state| {
            assert_eq!((state.awdl, &state.registered[..]), (1, &[PEER][..]));
            assert!(state.sets.is_empty(), "{:?}", state.sets);
        });
    }
}

#[test]
fn awdl_is_claimed_only_where_it_was_off_and_went_on() {
    let running = Fake::default();
    running.with(|state| state.awdl = 1);
    assert!(started(running.clone(), &[]).is_empty());
    assert!(running.with(|state| state.sets.is_empty()));
    for (refused, claimed) in [(None, true), (Some(wire::AWDL), false)] {
        let firmware = Fake::default();
        firmware.with(|state| state.unwritable.extend(refused));
        assert_eq!(started_awdl(started(firmware, &[]).steps(), 9), claimed);
    }
}

#[test]
fn an_interface_made_here_needs_no_answer_to_be_turned_on() {
    let firmware = Fake::default();
    firmware.with(|state| state.unreadable = vec![wire::AWDL]);
    let made = Step::NativeInterface {
        station: "wlan0".into(),
        index: Some(9),
    };
    let journal = started(firmware.clone(), std::slice::from_ref(&made));
    assert_eq!(journal.steps(), [made, Step::NativeAwdl { index: 9 }]);
    assert_eq!(firmware.with(|state| state.awdl), 1);
}

#[test]
fn awdl_that_may_have_gone_on_is_kept_to_be_turned_off() {
    let on = Step::NativeAwdl { index: 9 };
    for code in [libc::EIO, libc::ENOMEM, libc::ENOBUFS, libc::ETIMEDOUT] {
        let firmware = Fake::default();
        firmware.with(|state| state.lost = Some((wire::AWDL, code)));
        let journal = started(firmware.clone(), &[]);
        assert_eq!(firmware.with(|state| state.awdl), 1);
        assert_eq!(journal.steps(), std::slice::from_ref(&on), "{code}");
    }
    let firmware = Fake::default();
    firmware.with(|state| state.unwritable = vec![wire::AWDL]);
    assert!(started(firmware, &[]).is_empty());
}

#[test]
fn a_radio_an_ended_session_left_on_is_taken_up_again() {
    let root = tempfile::tempdir().unwrap();
    let run = RunDir::new(root.path());
    assert!(!left_on(&run, 9));
    let mut journal = Journal::open(&run).unwrap();
    journal.record(Step::NativeAwdl { index: 9 }).unwrap();
    assert!(!left_on(&run, 9), "its session is still there");
    drop(journal);
    assert!(left_on(&run, 9) && !left_on(&run, 10));
}
