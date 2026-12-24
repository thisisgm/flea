//! A named SMB share tries the system keyring before the card asks, and an address already mounted opens as it stands.
use super::mount::{Effect, Mounts, Request};
use crate::g2::device_rail::{process::Outcome, secret::Secret};

const SHARE: &str = "smb://gm@nas.local/media";
const ROOT: &str = "smb://gm@nas.local/";

fn request(uri: &str, password: &[u8]) -> Request {
    Request {
        id: 0,
        uri: uri.into(),
        label: "Media".into(),
        origin: 4,
        mounted: false,
        authenticated: !password.is_empty(),
        password: Secret::from_bytes(password),
        remember: false,
    }
}

fn mounts() -> Mounts {
    Mounts {
        auth_binary: "/fixture/auth".into(),
        ..Mounts::default()
    }
}

/// Ends the job `effects` started and returns what follows.
fn answer(mounts: &mut Mounts, effects: &[Effect], code: i32, stdout: &str) -> Vec<Effect> {
    let phase = effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Run { phase, .. } => Some(*phase),
            _ => None,
        })
        .expect("a job is running");
    let out = Outcome {
        code,
        stdout: stdout.into(),
        stderr: String::new(),
    };
    mounts.exited(mounts.generation, phase, &out, 1)
}

fn argv(effects: &[Effect]) -> Vec<String> {
    match effects {
        [Effect::Run { job, .. }] => {
            assert!(job.stdin.is_none(), "nothing is typed for the user");
            job.command_line()
                .map(|part| part.to_string_lossy().into_owned())
                .collect()
        }
        other => panic!("one job expected, got {other:?}"),
    }
}

fn asked(effects: &[Effect]) -> Vec<(&'static str, bool)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Retry {
                error,
                connect_failed,
                ..
            } => Some((*error, *connect_failed)),
            _ => None,
        })
        .collect()
}

fn listed(effects: &[Effect]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Shares { names, .. } if names == &["media"]))
}

#[test]
fn keyring_reconnect_opens_a_saved_share_without_the_card() {
    let mut mounts = mounts();
    let effects = mounts.open_share(request(SHARE, b""), 0);
    assert_eq!(argv(&effects), ["gio", "mount", "--", SHARE]);
    assert_eq!(mounts.deadline(), Some(15_000), "the attempt is bounded");
    let effects = answer(&mut mounts, &effects, 0, "");
    let effects = answer(&mut mounts, &effects, 0, "local path: /fixture/media\n");
    assert!(asked(&effects).is_empty());
    assert!(effects.iter().any(
        |effect| matches!(effect, Effect::EnsureBridge { path, .. } if path == "/fixture/media")
    ));
}

#[test]
fn keyring_refusal_asks_once_and_calls_nothing_a_failure() {
    for uri in [SHARE, ROOT] {
        let mut mounts = mounts();
        let mut effects = mounts.open_share(request(uri, b""), 0);
        while asked(&effects).is_empty() {
            effects = answer(&mut mounts, &effects, 2, "");
        }
        assert_eq!(asked(&effects), [("network.password_needed", false)]);
        assert_eq!(effects.len(), 1, "the card alone speaks: {effects:?}");
        assert!(!mounts.busy(), "nothing retries by itself");
    }
}

#[test]
fn keyring_that_never_answers_hands_over_to_the_card() {
    let mut mounts = mounts();
    mounts.open_share(request(SHARE, b""), 0);
    let effects = mounts.tick(15_000);
    assert!(matches!(effects[0], Effect::Kill(_)));
    assert_eq!(asked(&effects), [("network.password_needed", false)]);
    assert_eq!(effects.len(), 2);
    assert!(!mounts.busy());
}

#[test]
fn keyring_leaves_guests_and_other_protocols_as_they_were() {
    let mut mounts = mounts();
    let effects = mounts.open_share(request("smb://nas.local/media", b""), 0);
    assert_eq!(argv(&effects)[..3], ["gio", "mount", "--anonymous"]);
    mounts.stop_all();
    let effects = mounts.open_share(request("davs://gm@nas.local/dav", b""), 0);
    assert_eq!(asked(&effects), [("network.password_needed", false)]);
}

// `gio mount smb://user@host/` exits 2, "Location is already mounted", for a root that lists its shares.
#[test]
fn an_already_mounted_root_lists_its_shares() {
    for password in [&b""[..], b"fixture-password"] {
        let mut mounts = mounts();
        let effects = mounts.open_share(request(ROOT, password), 0);
        let effects = answer(&mut mounts, &effects, 2, "");
        let effects = answer(&mut mounts, &effects, 0, "type: directory\n");
        let effects = answer(&mut mounts, &effects, 0, "media\n");
        assert!(listed(&effects), "{effects:?}");
        assert!(asked(&effects).is_empty());
        assert!(
            !mounts.has_credentials(4),
            "a password no server took is not kept"
        );
    }
}

#[test]
fn a_root_that_will_not_list_keeps_its_first_error() {
    for (password, error) in [
        (&b""[..], ("network.password_needed", false)),
        (b"fixture-password", ("network.failed", true)),
    ] {
        let mut mounts = mounts();
        let effects = mounts.open_share(request(ROOT, password), 0);
        let effects = answer(&mut mounts, &effects, 2, "");
        let effects = answer(&mut mounts, &effects, 2, "");
        let effects = answer(&mut mounts, &effects, 2, "");
        assert_eq!(asked(&effects), [error]);
    }
}

// The helper exits 1 when gio mounts without asking, which is what a stored password makes it do.
#[test]
fn a_typed_password_the_keyring_beat_still_opens_the_share() {
    let mut mounts = mounts();
    let effects = mounts.open_share(request(SHARE, b"fixture-password"), 0);
    let effects = answer(&mut mounts, &effects, 1, "");
    let effects = answer(&mut mounts, &effects, 0, "local path: /fixture/media\n");
    assert!(asked(&effects).is_empty());
    assert!(effects
        .iter()
        .any(|effect| matches!(effect, Effect::EnsureBridge { .. })));
}

#[test]
fn a_refused_typed_password_still_fails_and_other_protocols_fail_at_once() {
    let mut smb = mounts();
    let effects = smb.open_share(request(SHARE, b"mistyped"), 0);
    let effects = answer(&mut smb, &effects, 1, "");
    let effects = answer(&mut smb, &effects, 2, "");
    assert_eq!(asked(&effects), [("network.failed", true)]);
    let mut dav = mounts();
    let effects = dav.open_share(request("davs://gm@nas.local/dav", b"mistyped"), 0);
    let effects = answer(&mut dav, &effects, 1, "");
    assert_eq!(asked(&effects), [("network.failed", true)]);
}
