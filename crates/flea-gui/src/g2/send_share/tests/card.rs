use super::*;

#[test]
fn a_card_verdict_is_consumed_even_after_the_card_closes() {
    let i18n = english();
    let wire = Fake::default();
    let mut send = ProviderSend::default();
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    send.scan_localsend_for_card(&wire, &i18n);
    send.line(
        r#"{"t":"localsendpeers","id":1,"peers":[{"name":"Clean Lemon","address":"10.0.0.7"}],"reason":""}"#,
        &i18n,
        0,
    );
    let paths = ["/files/report.pdf".to_string()];
    let actions = send.send_localsend(&wire, "ip:10.0.0.7", &paths, &i18n);
    assert!(matches!(actions.as_slice(), [Action::Say(_, false)]));
    let request = send.send_asked_after(0).expect("a queued send");
    send.mark_card_send(request);

    // Closing the card does not turn its cancellation into a new footer error.
    assert!(send
        .line(
            &format!(
                r#"{{"t":"localsendsent","id":{request},"ok":false,"reason":"Send cancelled."}}"#
            ),
            &i18n,
            1,
        )
        .is_empty());
    assert_eq!(send.live_sends(), 0);
}

#[test]
fn card_scans_coalesce_and_retry_without_a_warm_window() {
    let i18n = english();
    for code in ["appOpen", "failed", "noPeers", ""] {
        let mut sender = ProviderSend::default();
        let wire = Fake::default();
        sender.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
        assert!(wire.lines.borrow().is_empty());
        sender.scan_localsend_for_card(&wire, &i18n);
        sender.scan_localsend_for_card(&wire, &i18n);
        assert_eq!(wire.lines.borrow().len(), 1, "{code}");
        assert!(sender.localsend_checking());
        sender.line(
            &format!(r#"{{"t":"localsendpeers","id":1,"peers":[],"code":"{code}","reason":""}}"#),
            &i18n,
            3,
        );
        assert!(!sender.localsend_checking());
        sender.scan_localsend_for_card(&wire, &i18n);
        assert_eq!(wire.lines.borrow().len(), 2, "{code}");
        assert!(sender.localsend_checking());
    }
}

#[test]
fn a_finished_card_discovery_reopens_immediately() {
    let i18n = english();
    for code in ["appOpen", "failed"] {
        let mut sender = ProviderSend::default();
        let wire = Fake::default();
        sender.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
        sender.scan_localsend_for_card(&wire, &i18n);
        sender.line(
            &format!(r#"{{"t":"localsendpeers","id":1,"peers":[],"code":"{code}","reason":"unavailable"}}"#),
            &i18n,
            50,
        );
        assert_eq!(wire.lines.borrow().len(), 1);
        sender.scan_localsend_for_card(&wire, &i18n);
        assert_eq!(
            wire.lines.borrow().len(),
            2,
            "{code} should retry before the warm window"
        );
    }
}
