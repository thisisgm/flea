//! A keyless SFTP mount that fails: what a Tailnet machine's helper answered, and what a plain address leads to.
use super::mount::{Effect, Mounts, Phase, Request};
use crate::g2::device_rail::{process::Outcome, secret::Secret};

const NAS: &str = "nas.tail.ts.net (100.64.0.7)";

fn request(uri: &str) -> Request {
    Request {
        id: 0,
        uri: uri.into(),
        label: "nas".into(),
        origin: 7,
        mounted: false,
        authenticated: false,
        password: Secret::new(),
        remember: false,
    }
}

fn open(uri: &str, identities: &[&str]) -> Mounts {
    let mut mounts = Mounts::default();
    let identities = identities.iter().map(|text| text.to_string()).collect();
    let effects = mounts.open_verified(request(uri), identities, 0);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Run {
            phase: Phase::Mount,
            ..
        }]
    ));
    mounts
}

/// The reason the Connect card opens with, and the address it is filled with.
fn retry(effects: &[Effect]) -> Option<(&'static str, &str)> {
    effects.iter().find_map(|effect| match effect {
        Effect::Retry { error, uri, .. } => Some((*error, uri.as_str())),
        _ => None,
    })
}

fn asks_info(effects: &[Effect]) -> bool {
    matches!(
        effects,
        [Effect::Run {
            phase: Phase::Info,
            ..
        }]
    )
}

#[test]
fn a_tailnet_machine_that_wants_a_password_opens_the_card_with_its_address() {
    for uri in ["sftp://nas.tail.ts.net/", "sftp://gm@nas.tail.ts.net/"] {
        let mut mounts = open(uri, &[NAS]);
        let effects = mounts.exited(mounts.generation, Phase::Mount, &Outcome::code(77), 1);
        let (error, address) = retry(&effects).expect("the card opens");
        assert_eq!(error, "network.password_needed");
        assert_eq!(address.trim_end_matches('/'), uri.trim_end_matches('/'));
        assert!(!mounts.busy(), "{uri} lists no shares");
    }
}

#[test]
fn a_refused_tailnet_host_key_never_asks_for_a_password() {
    for uri in ["sftp://nas.tail.ts.net/", "sftp://gm@nas.tail.ts.net/"] {
        let mut mounts = open(uri, &[NAS]);
        let effects = mounts.exited(mounts.generation, Phase::Mount, &Outcome::code(1), 1);
        assert!(asks_info(&effects), "it may be mounted already");
        let effects = mounts.exited(mounts.generation, Phase::Info, &Outcome::code(2), 2);
        assert_eq!(retry(&effects).unwrap().0, "network.refused", "{uri}");
    }
}

#[test]
fn a_tailnet_helper_that_timed_out_or_never_ran_says_so() {
    for (code, reason) in [(124, "network.no_answer"), (127, "network.no_prompt")] {
        let mut mounts = open("sftp://nas.tail.ts.net/", &[NAS]);
        let effects = mounts.exited(mounts.generation, Phase::Mount, &Outcome::code(code), 1);
        assert_eq!(retry(&effects).unwrap().0, reason);
    }
}

#[test]
fn an_sftp_root_without_a_login_that_fails_asks_for_the_password_and_lists_nothing() {
    let mut mounts = open("sftp://nas.tail.ts.net/", &[]);
    let effects = mounts.exited(mounts.generation, Phase::Mount, &Outcome::code(2), 1);
    assert!(asks_info(&effects));
    let effects = mounts.exited(mounts.generation, Phase::Info, &Outcome::code(2), 2);
    assert_eq!(retry(&effects).unwrap().0, "network.password_needed");
    // An smb root still lists its shares, whether or not the anonymous mount took.
    let mut mounts = open("smb://nas.tail.ts.net/", &[]);
    mounts.exited(mounts.generation, Phase::Mount, &Outcome::code(2), 1);
    let effects = mounts.exited(mounts.generation, Phase::Info, &Outcome::code(2), 2);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Run {
            phase: Phase::Shares,
            ..
        }]
    ));
}

#[test]
fn a_tailnet_mount_waits_exactly_as_long_as_its_helper_may_run() {
    let mut mounts = Mounts::default();
    let effects = mounts.open_verified(
        request("sftp://nas.tail.ts.net/"),
        vec![NAS.to_owned()],
        1_000,
    );
    let [Effect::Run { job, .. }] = effects.as_slice() else {
        panic!("one helper: {effects:?}");
    };
    let limit: u64 = job.argv[2].parse().unwrap();
    assert_eq!(job.argv[..2], ["timeout", "--"]);
    assert_eq!(mounts.deadline(), Some(1_000 + limit * 1_000));
    assert_eq!(
        open("sftp://nas.tail.ts.net/", &[]).deadline(),
        Some(15_000)
    );
}
