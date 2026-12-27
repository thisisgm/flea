//! Taildrop status discovery across pane backend failure and absent send helpers.
use super::*;

// r2-3: the status run is a host process, so a backend death neither starts a second run nor drops its answer.
#[test]
fn r2_f_a_backend_death_never_starts_a_second_status_run() {
    let (mut send, wire) = (ProviderSend::default(), Fake::default());
    assert_eq!(
        status_runs(&send.menu_opened(&wire, &facts(), Some(&states()), &[], 0)),
        1
    );
    send.backend_dead();
    let again = send.menu_opened(&wire, &facts(), Some(&states()), &[], 3000);
    assert_eq!(
        status_runs(&again),
        0,
        "a second tailscale status run started while the first still runs"
    );
}

#[test]
fn r2_g_a_status_answer_after_a_backend_death_still_lands() {
    let (mut send, wire, i18n) = (ProviderSend::default(), Fake::default(), english());
    send.menu_opened(&wire, &facts(), Some(&states()), &[], 0);
    send.backend_dead();
    send.taildrop_done(FIRST_RUN, 0, &ready_status(), "", &i18n);
    assert_eq!(
        send.peers_for(Role::Tailscale).len(),
        1,
        "the host's status answer was dropped"
    );
}

// A missing send script starts no status run, so a stale pick reads the gone peer, never "checking".
#[test]
fn a_missing_send_script_never_reads_as_checking() {
    let mut send = ProviderSend::default();
    let facts = Facts {
        send_command: String::new(),
        ..facts()
    };
    let opened = send.menu_opened(&Fake::default(), &facts, Some(&states()), &[], 0);
    assert_eq!(
        status_runs(&opened),
        0,
        "a missing send script starts no status run"
    );
    assert!(
        !send.taildrop_refreshing(),
        "a missing send script leaves no run in flight"
    );
    let i18n = english();
    let wire = Fake::default();
    assert_eq!(
        send.send_taildrop(
            &wire,
            "nodekey:owned",
            &["/home/gm/a.txt".to_string()],
            41,
            &i18n
        ),
        vec![Action::Say(
            "That Taildrop peer is no longer available.".into(),
            true
        )]
    );
}
