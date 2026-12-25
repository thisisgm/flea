use super::*;

#[test]
fn enter_sends_the_identity_not_a_duplicate_name() {
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![
            device("ip:192.0.2.1", "Twin", "192.0.2.1"),
            device("ip:192.0.2.2", "Twin", "192.0.2.2"),
        ],
    );
    card.move_cursor(1);
    assert_eq!(
        card.confirm(),
        vec![Effect::Send {
            peer: "ip:192.0.2.2".into()
        }]
    );
    assert_eq!(card.phase, Phase::Sending);
    assert_eq!(card.peer, "Twin");
    assert!(!card.answer(
        true,
        true,
        None,
        vec![device("ip:192.0.2.9", "Other", "192.0.2.9")]
    ));
    assert_eq!(card.verdict(true, String::new()), vec![Effect::Closed]);
    assert!(!card.opened);
}

#[test]
fn a_failed_transfer_stays_red_and_can_scan_again() {
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![device("ip:192.0.2.1", "One", "192.0.2.1")],
    );
    card.confirm();
    card.sent(7);
    assert_eq!(
        card.verdict(false, "LocalSend · Clean Lemon declined.".into()),
        Vec::new()
    );
    assert!(card.opened);
    assert_eq!(card.phase, Phase::Failed);
    assert!(card.phase.urgent());
    assert!(card.phase.retryable());
    assert_eq!(
        card.caption(&english()),
        "LocalSend · Clean Lemon declined."
    );
    assert_eq!(card.scan_again(), vec![Effect::Scan]);
    assert_eq!(card.phase, Phase::Looking);
    assert!(!card.phase.urgent());
}

#[test]
fn escape_ends_only_the_job_the_backend_named() {
    for phase in [Phase::Looking, Phase::Empty, Phase::Refused, Phase::Ready] {
        let mut card = open();
        card.phase = phase;
        assert_eq!(card.leave(), vec![Effect::Closed]);
    }
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![device("ip:192.0.2.1", "One", "192.0.2.1")],
    );
    card.confirm();
    card.sent(7);
    assert_eq!(
        card.leave(),
        vec![Effect::CancelRequest { request: 7 }, Effect::Closed]
    );
    let mut card = open();
    card.answer(
        false,
        true,
        None,
        vec![device("ip:192.0.2.1", "One", "192.0.2.1")],
    );
    card.confirm();
    card.sent(7);
    assert!(card.bind_job(7, 41));
    assert!(!card.bind_job(8, 42));
    assert_eq!(
        card.leave(),
        vec![Effect::Cancel { job: 41 }, Effect::Closed]
    );
}

#[test]
fn empty_refused_and_waiting_answer_enter_their_own_way() {
    let mut card = open();
    card.phase = Phase::Looking;
    assert_eq!(card.confirm(), Vec::new());
    for phase in [Phase::Empty, Phase::Refused, Phase::Failed] {
        let mut card = open();
        card.phase = phase;
        assert_eq!(card.confirm(), vec![Effect::Scan]);
    }
    let mut card = open();
    card.phase = Phase::Sending;
    assert_eq!(card.confirm(), Vec::new());
}
