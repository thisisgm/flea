use super::*;

const HOME: &str = "8d2c9f8e-1b4f-4d47-9a45-3b0c2a6f1e10";

fn words(all: &[&str]) -> Vec<String> {
    all.iter().map(|word| (*word).to_string()).collect()
}

#[test]
fn the_radio_runs_under_the_handback_with_its_own_argv_unchanged() {
    let radio = words(&["owly", "radio", "up", "--for", "600"]);
    assert_eq!(
        argv("/proc/self/exe", "Wi-Fi did not reconnect.", radio),
        [
            "/proc/self/exe",
            FLAG,
            "Wi-Fi did not reconnect.",
            "--",
            "owly",
            "radio",
            "up",
            "--for",
            "600"
        ]
    );
}

// Omdrop's radio is its backend's, so it never runs under the handback and never shows the card.
#[test]
fn a_radio_that_is_not_owlys_runs_as_it_is() {
    let omdrop = words(&["omdrop", "on"]);
    assert_eq!(
        argv("/proc/self/exe", "Wi-Fi did not reconnect.", omdrop.clone()),
        omdrop
    );
}

#[test]
fn only_a_whole_handback_request_is_taken() {
    assert_eq!(dispatch(&words(&["/home/gm/Pictures"])), None);
    assert_eq!(dispatch(&[]), None);
    assert_eq!(dispatch(&words(&[FLAG, "body"])), Some(2));
    assert_eq!(dispatch(&words(&[FLAG, "body", "--"])), Some(2));
    assert_eq!(dispatch(&words(&[FLAG, "body", "owly", "radio"])), Some(2));
}

// A stand-in owly in a marked root: warns as owly 0.4.3 does, then exits 3; a second dies by SIGTERM.
#[test]
fn owlys_status_lines_and_warning_come_through_the_handback() {
    let root = std::env::temp_dir().join(format!("flea-handback-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    let warns = root.join("warns");
    let script = format!(
        "#!/bin/sh\necho 'owly: the radio went down: expired' >&2\nprintf '\\033[33m WARN\\033[0m \\033[2mowly::wifi\\033[0m\\033[2m:\\033[0m {HOME} didn'\\''t come back up on wlp3s0\\n' >&2\nexit 3\n"
    );
    std::fs::write(&warns, script).unwrap();
    flea::executable_file::write(&warns, &std::fs::read(&warns).unwrap(), 0o755).unwrap();
    let (code, warned) = owly(&[warns.to_string_lossy().into_owned()]);
    assert_eq!(code, 3);
    assert_eq!(
        warned,
        [airdrop_wifi::Connection {
            uuid: HOME.into(),
            device: "wlp3s0".into()
        }]
    );
    let dies = root.join("dies");
    std::fs::write(&dies, "#!/bin/sh\nkill -TERM $$\n").unwrap();
    flea::executable_file::write(&dies, &std::fs::read(&dies).unwrap(), 0o755).unwrap();
    assert_eq!(
        owly(&[dies.to_string_lossy().into_owned()]),
        (128 + SIGTERM, Vec::new())
    );
    let missing = root.join("no-owly");
    assert_eq!(
        owly(&[missing.to_string_lossy().into_owned()]),
        (NOT_RUN, Vec::new())
    );
    assert_eq!(CHILD.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_file(&warns);
    let _ = std::fs::remove_file(&dies);
    let _ = std::fs::remove_file(root.join(".flea-test-sandbox"));
    let _ = std::fs::remove_dir(&root);
}

// The carry a cut-short give-back left is read once; one older than CARRY_FRESH belonged to a lease that never started.
#[test]
fn a_fresh_carry_is_taken_once_and_a_stale_one_is_dropped() {
    let root = std::env::temp_dir().join(format!("flea-carry-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    let carry = root.join(CARRY_FILE);
    let home = airdrop_wifi::Connection {
        uuid: HOME.into(),
        device: "wlp3s0".into(),
    };
    std::fs::write(
        &carry,
        airdrop_wifi::carry_text(std::slice::from_ref(&home)),
    )
    .unwrap();
    assert_eq!(take_carry(&carry), std::slice::from_ref(&home));
    assert!(!carry.exists());
    assert!(take_carry(&carry).is_empty());
    std::fs::write(&carry, airdrop_wifi::carry_text(&[home])).unwrap();
    let old = std::time::SystemTime::now() - CARRY_FRESH - Duration::from_secs(1);
    std::fs::File::options()
        .write(true)
        .open(&carry)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert!(take_carry(&carry).is_empty());
    assert!(!carry.exists());
    let _ = std::fs::remove_file(root.join(".flea-test-sandbox"));
    let _ = std::fs::remove_dir(&root);
}
