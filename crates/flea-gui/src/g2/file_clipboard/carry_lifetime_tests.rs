//! Offer leases do not impose a lifetime on the source's own carry.
use super::{Carrying, Endpoint, Fixture, Network, TestAppContext, PEER};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(30);

fn advance(scheduler_app: &TestAppContext, endpoints: &[&Endpoint], by: Duration) {
    scheduler_app.run_until_parked();
    for endpoint in endpoints {
        endpoint.clock.advance(by);
    }
    scheduler_app.advance_clock(by);
    scheduler_app.run_until_parked();
}

#[test]
fn carry_lifetime_single_window_still_lands_after_sixty_seconds() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(3).build();
    let mut source = Endpoint::source(&scheduler_app, &Network::default(), &fixture);
    source.lift(&fixture);
    advance(&scheduler_app, &[&source], Duration::from_secs(61));
    assert!(source.active(), "SOURCE_CARRY_MUST_NOT_EXPIRE");
    assert!(
        source
            .land(&fixture.root.join("dest/folder"))
            .contains(r#""c":"collisions""#),
        "AGED_LOCAL_CARRY_MUST_REACH_OP1"
    );
}

#[test]
fn carry_lifetime_peer_drops_a_lapsed_offer_without_cancelling_source() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(4).build();
    let network = Network::default();
    let mut source = Endpoint::source(&scheduler_app, &network, &fixture);
    let mut peer = Endpoint::peer(&scheduler_app, &network, &fixture);
    source.lift(&fixture);
    assert!(peer.active());
    network.disconnect(PEER);
    for _ in 0..2 {
        advance(&scheduler_app, &[&source, &peer], REFRESH);
    }
    assert!(
        peer.cx
            .update(|cx| cx.global::<Carrying>().ipc.current.is_none()),
        "PEER_MUST_DROP_LAPSED_OFFER_AT_EXPIRY"
    );
    assert!(source.active(), "PEER_EXPIRY_MUST_NOT_CANCEL_SOURCE");
    source.peek();
}

#[test]
fn carry_lifetime_refresh_keeps_a_cross_process_landing_after_ninety_seconds() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(5).build();
    let network = Network::default();
    let mut source = Endpoint::source(&scheduler_app, &network, &fixture);
    source.lift(&fixture);
    let first = source.peek();
    for _ in 0..3 {
        advance(&scheduler_app, &[&source], REFRESH);
    }
    assert!(source.active(), "REFRESH_MUST_KEEP_SOURCE_CARRY");
    let refreshed = source.peek();
    assert_eq!(
        first.lift_stamp, refreshed.lift_stamp,
        "REFRESH_MUST_KEEP_LIFT_ORDER"
    );
    assert_ne!(first.token, refreshed.token, "SOURCE_MUST_REFRESH_OFFER");
    assert_eq!(source.call("carryClaim", vec![first.token]), "false");
    let mut peer = Endpoint::peer(&scheduler_app, &network, &fixture);
    peer.clock.advance(REFRESH * 3);
    scheduler_app.run_until_parked();
    assert!(peer.active(), "LATE_PEER_MUST_DISCOVER_REFRESHED_OFFER");
    let sent = peer.land(&fixture.root.join("dest/folder"));
    assert!(
        sent.contains(r#""c":"collisions""#) && sent.contains(r#""op":"move""#),
        "REFRESHED_CARRY_MUST_REACH_OP1: {sent}"
    );
    assert!(!source.active());
}

#[test]
fn carry_lifetime_refresh_keeps_previous_lease_escape_and_claim_valid() {
    for (seed, function) in [(6, "carryCancel"), (7, "carryClaim")] {
        let fixture = Fixture::new();
        let scheduler_app = TestAppContext::builder().with_seed(seed).build();
        let mut source = Endpoint::source(&scheduler_app, &Network::default(), &fixture);
        source.lift(&fixture);
        let first = source.peek();
        advance(&scheduler_app, &[&source], REFRESH);
        assert_ne!(first.token, source.peek().token);
        assert_eq!(source.call(function, vec![first.token.clone()]), "true");
        assert!(
            !source.active(),
            "REFRESH_MUST_NOT_INVALIDATE_PEER_ESCAPE_OR_CLAIM"
        );
        assert_eq!(source.call("carryClaim", vec![first.token]), "false");
    }
}
