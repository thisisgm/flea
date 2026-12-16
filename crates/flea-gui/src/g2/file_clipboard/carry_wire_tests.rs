use super::{
    carry::Flock,
    carry_clock::{CarryClock, Clock},
    carry_ipc::State,
    carry_wire::{Offer, LIFETIME_MS},
};
use crate::row::marks::{Language, Mark};
use flea::ui_logic_file_clipboard::carry::{Lifted, Source};

const PID: u32 = 42;

fn offer(clock: &Clock) -> Offer {
    Offer::new(
        Lifted {
            rows: vec![1, 5],
            paths: vec!["/a/quo\"te".into(), "/a/new\nline".into()],
            source: Source {
                window: u64::MAX,
                side: 1,
                folder: "/a".into(),
                listing: u64::MAX - 1,
            },
            serial: 17,
        },
        Flock {
            marks: vec![
                Mark::FolderOpen,
                Mark::Language(Language::for_slug("rust").unwrap()),
            ],
            name: "quo\"te".into(),
        },
        0,
        PID,
        clock,
    )
}

#[test]
fn carry_wire_roundtrip_keeps_large_ids_exact_paths_and_language_marks() {
    let clock = Clock::default();
    let offer = offer(&clock);
    assert_eq!(Offer::decode(&offer.encode(), &clock), Some(offer));
}

#[test]
fn carry_wire_expired_or_partial_payload_never_rides() {
    let clock = Clock::default();
    let mut offer = offer(&clock);
    clock.advance(std::time::Duration::from_millis(LIFETIME_MS as u64));
    assert!(Offer::decode(&offer.encode(), &clock).is_none());
    offer.expires = clock.now() + 30_000;
    offer.lifted.paths.pop();
    assert!(Offer::decode(&offer.encode(), &clock).is_none());
    offer.lifted.paths.push("relative".into());
    assert!(Offer::decode(&offer.encode(), &clock).is_none());
}

#[test]
fn carry_wire_cancel_before_offer_cannot_resurrect_it_or_replace_a_newer_lift() {
    let clock = Clock::default();
    let offer = offer(&clock);
    let mut state = State::default();
    state.retire(offer.token.clone());
    assert!(!state.admit(&offer));
    let newer = Offer::new(
        offer.lifted.clone(),
        offer.flock.clone(),
        offer.stamp,
        PID,
        &clock,
    );
    assert!(state.admit(&newer));
    assert!(!state.admit(&offer));
}

#[test]
fn carry_wire_refresh_cannot_replace_a_newer_lift() {
    let clock = Clock::default();
    let first = offer(&clock);
    let mut newer = Offer::new(
        first.lifted.clone(),
        first.flock.clone(),
        first.stamp,
        PID + 1,
        &clock,
    );
    newer.lifted.serial += 1;
    let mut refresh = Offer::new(
        first.lifted.clone(),
        first.flock.clone(),
        newer.stamp,
        PID,
        &clock,
    );
    refresh.lift_stamp = first.lift_stamp;
    assert!(refresh.stamp > newer.stamp);
    let mut peer = State::default();
    assert!(peer.admit(&newer));
    assert!(
        !peer.admit(&refresh),
        "OLD_REFRESH_MUST_NOT_REPLACE_NEWER_LIFT"
    );
    let mut source = State::default();
    assert!(source.admit(&refresh));
    assert!(
        source.admit(&newer),
        "NEWER_LIFT_MUST_REPLACE_OLDER_REFRESH"
    );
}

#[test]
fn carry_wire_dropped_lift_refresh_cannot_return() {
    let clock = Clock::default();
    let first = offer(&clock);
    let mut peer = State::default();
    assert!(peer.admit(&first));
    peer.drop_lift(&first);
    let mut refresh = Offer::new(
        first.lifted.clone(),
        first.flock.clone(),
        first.stamp,
        PID,
        &clock,
    );
    refresh.lift_stamp = first.lift_stamp;
    assert!(!peer.admit(&refresh), "DROPPED_LIFT_REFRESH_MUST_STAY_OUT");
    let newer = Offer::new(
        first.lifted.clone(),
        first.flock.clone(),
        refresh.stamp,
        PID,
        &clock,
    );
    assert!(peer.admit(&newer), "NEWER_LIFT_MUST_STILL_RIDE");
}
