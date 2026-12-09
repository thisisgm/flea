//! flea --unlock on a FileVault partition refuses as the rail does: the rail's sentence on stderr, no card, no mount.
use crate::backend::testdir::TestDir;
use std::process::{Command, Output};

const SAID: &str = "Flea cannot unlock FileVault, so open Backup on a Mac.";
const LISTING: &str = r#"{"blockdevices":[
{"name":"sdy","path":"/dev/sdy","type":"disk","model":"Portable SSD","rm":true,"tran":"usb","size":128000000000,"mountpoints":[null],"children":[
{"name":"sdy1","path":"/dev/sdy1","type":"part","label":"Backup","fstype":"cs_fvault2","fsver":"1","rm":true,"size":64000000000,"mountpoints":[null]},
{"name":"sdy2","path":"/dev/sdy2","type":"part","label":"Archive","fstype":"crypto_LUKS","fsver":"2","rm":true,"size":64000000000,"mountpoints":[null]}]}
]}"#;

fn unlock(device: &str) -> (Output, String) {
    unlock_with(device, LISTING, "cat")
}

// lsblk prints the fixture listing; gio and udisksctl only log that they ran and fail.
fn unlock_with(device: &str, fixture: &str, lsblk: &str) -> (Output, String) {
    let root = TestDir::new("unlock-filevault");
    let bin = root.dir("bin");
    let calls = root.join("calls.log");
    let listing = root.file("bin/listing.json", fixture);
    root.script(
        "bin/lsblk",
        &format!("#!/bin/sh\n{lsblk} '{}'\n", listing.display()),
    );
    for name in ["gio", "udisksctl"] {
        root.script(
            &format!("bin/{name}"),
            &format!(
                "#!/bin/sh\necho {name} \"$@\" >> '{}'\nexit 1\n",
                calls.display()
            ),
        );
    }
    let binary = crate::cargo_artifacts::binary("flea");
    assert!(
        binary.is_file(),
        "build the flea binary first: {}",
        binary.display()
    );
    let output = Command::new(binary)
        .args(["--unlock", device])
        .env_clear()
        .env("HOME", root.path())
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env("XDG_CACHE_HOME", root.join("cache"))
        .env("XDG_RUNTIME_DIR", root.path())
        .env("OMARCHY_PATH", root.join("no-omarchy"))
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .expect("run flea --unlock");
    let ran = std::fs::read_to_string(&calls).unwrap_or_default();
    (output, ran)
}

#[test]
fn unlock_on_filevault_says_the_rails_sentence_and_opens_nothing() {
    let (output, ran) = unlock("/dev/sdy1");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(SAID), "the rail's sentence: {stderr}");
    assert_eq!(output.status.code(), Some(1));
    assert!(!stderr.contains("graphical session"));
    assert_eq!(ran, "", "no mount or unlock is tried");
}

#[test]
fn unlock_on_luks_still_goes_on_to_the_card() {
    let (output, _) = unlock("/dev/sdy2");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("FileVault"),
        "a LUKS container is not refused: {stderr}"
    );
    assert!(
        stderr.contains("graphical session"),
        "with no display it stops where it always did: {stderr}"
    );
}

#[test]
fn unlock_through_a_link_to_filevault_is_refused_too() {
    // Under output() stdin is /dev/null, so /dev/stdin is a link that resolves to it, as a by-label link resolves.
    let linked = LISTING.replace("/dev/sdy1", "/dev/null");
    let (output, ran) = unlock_with("/dev/stdin", &linked, "cat");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(SAID),
        "the link is the FileVault row: {stderr}"
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(!stderr.contains("graphical session"));
    assert_eq!(ran, "", "no mount or unlock is tried");
}

#[test]
fn a_failing_lsblk_is_named_and_the_old_path_goes_on() {
    let (output, _) = unlock_with("/dev/sdy1", LISTING, "exit 3 #");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("flea: lsblk exited with"), "{stderr}");
    assert!(stderr.contains("graphical session"), "{stderr}");
}

#[test]
fn a_hung_lsblk_is_given_up_on_and_the_old_path_goes_on() {
    let started = std::time::Instant::now();
    let (output, _) = unlock_with("/dev/sdy1", LISTING, "exec sleep 30 #");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("lsblk did not answer within"), "{stderr}");
    assert!(stderr.contains("graphical session"), "{stderr}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "the wait is bounded"
    );
}
