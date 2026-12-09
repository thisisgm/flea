//! A BitLocker recovery key reaches udisks in the eight dashed groups cryptsetup reads, however it was typed.
use super::unlock::{Card, Effect};

// A made-up key in the recovery key's shape, never a real one.
const DASHED: &str = "111111-222222-333333-444444-555555-666666-777777-888888";

fn stdin_for(fstype: &str, typed: &str) -> Vec<u8> {
    let mut card = Card::new();
    card.open_for("/dev/sdb1", "Backup", 0, fstype, "2");
    card.type_text(typed);
    let effects = card.submit(0);
    let job = effects.iter().find_map(|effect| match effect {
        Effect::Start(_, job) => Some(job),
        _ => None,
    });
    let stdin = job.and_then(|job| job.stdin.as_ref());
    stdin
        .map(|secret| secret.expose().to_vec())
        .unwrap_or_default()
}

#[test]
fn a_bitlocker_recovery_key_reaches_udisks_dashed() {
    for typed in [
        DASHED.replace('-', ""),
        DASHED.replace('-', " "),
        format!(" {DASHED} "),
        DASHED.to_string(),
    ] {
        assert_eq!(
            stdin_for("BitLocker", &typed),
            DASHED.as_bytes(),
            "{typed:?} regroups into the dashed key"
        );
    }
}

#[test]
fn only_a_bitlocker_recovery_key_is_regrouped() {
    let bare = DASHED.replace('-', "");
    assert_eq!(
        stdin_for("crypto_LUKS", &bare),
        bare.as_bytes(),
        "a LUKS passphrase is the user's own"
    );
    assert_eq!(stdin_for("BitLocker", "pass word 1"), b"pass word 1");
    assert_eq!(
        stdin_for("BitLocker", &bare[..47]),
        &bare.as_bytes()[..47],
        "47 digits are a password, not a key"
    );
    assert_eq!(
        stdin_for("BitLocker", &format!("{bare}1")),
        format!("{bare}1").as_bytes(),
        "49 digits are a password, not a key"
    );
}
