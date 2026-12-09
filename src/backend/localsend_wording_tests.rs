// The words a refused LocalSend run shows; each pins the sentence a person reads, not the branch that raises it.
use super::*;

// A refused pty call says why to the person and which call refused in the log, never the bare sentence.
#[test]
fn a_pty_setup_fault_carries_its_cause() {
    let message = setup_fault("posix_openpt", &std::io::Error::from_raw_os_error(24));
    assert_eq!(message, "LocalSend could not start: too many files are open.");
}

// A write the terminal's input side refuses is the CLI no longer answering, not a fault in a terminal.
#[test]
fn a_key_that_cannot_be_written_says_localsend_stopped_answering() {
    let unwritable = OwnedFd::from(std::fs::File::open("/dev/null").expect("/dev/null"));
    let error = press(&unwritable, KEY_ENTER).unwrap_err();
    assert!(error.starts_with("LocalSend stopped answering: ") && error.ends_with('.') && !error.contains("CLI"), "{}", error);
}

// Lines no fixture reaches (a pty that will not open, a descriptor that will not clone) are pinned by their source.
#[test]
fn retired_localsend_wording_is_gone_from_the_live_source() {
    let live = include_str!("localsend.rs").split("\n#[cfg(test)]\n#[path = \"localsend_tests.rs\"]").next().unwrap();
    for retired in ["its own CLI", "for its own", "terminal setup failed", "could not reach", "its own terminal", "could not name the terminal",
                    "could not size the terminal", "could not prepare a terminal", "could not open a terminal", "could not open {}"] {
        assert!(!live.contains(retired), "retired wording came back: {}", retired);
    }
    assert_eq!(live.matches("LocalSend could not start: {}.").count(), 7, "the setup helper, the slave open, its three clones and the two master clones");
    assert_eq!(live.matches("LocalSend stopped answering: {}.").count(), 3, "the three key writes");
    assert!(live.contains("LocalSend stopped before sending to {}."));
    assert!(!live.contains("NOT_STARTED"), "no setup refusal is the bare sentence");
    for step in ["posix_openpt", "grantpt", "unlockpt", "ptsname_r", "TIOCSWINSZ"] {
        assert!(live.contains(&format!("setup_fault(\"{}\"", step)), "{} names itself in the log", step);
    }
}

// localsend-cli 1.19 dropped `-f FILE` (#516): the files follow its send subcommand, after `--`.
#[test]
fn a_send_names_its_files_after_the_send_subcommand() {
    let paths = ["/home/a/photo.jpg".to_string(), "/home/a/-notes.txt".to_string()];
    assert_eq!(send_args(&paths), ["send", "--", "/home/a/photo.jpg", "/home/a/-notes.txt"]);
}

// Measured on localsend-cli 1.19.0: its argument parser refuses in lower case, and that line is the reason shown.
#[test]
fn an_argument_the_cli_refuses_is_its_reason_not_a_wait() {
    let log = "error: unexpected argument '-f' found\n\nUsage: localsend-cli [OPTIONS] [COMMAND]";
    assert_eq!(refusal(log).as_deref(), Some("LocalSend could not start: unexpected argument '-f' found."));
    assert_eq!(refusal("Error: Address already in use (os error 98)").as_deref(), Some("LocalSend is already running. Close it, then try again."));
}

// A CLI that ends without drawing the device or an error line ends the send at once, not at its deadline (#516).
#[test]
fn a_cli_that_exits_before_listing_the_device_ends_the_send_at_once() {
    let dir = crate::backend::testdir::TestDir::new("localsend-early-exit");
    let file = dir.path().join("photo.jpg");
    std::fs::write(&file, b"x").expect("a file to send");
    let (limit, start) = (Duration::from_secs(20), Instant::now());
    // drive() is the run past the turn, so a transfer the person has running holds no lock this test waits on.
    let result = drive("/usr/bin/true", "Clean Lemon", &[file.to_string_lossy().into_owned()], limit, &AtomicBool::new(false));
    assert_eq!(result.unwrap_err(), "LocalSend stopped before sending to Clean Lemon.");
    assert!(start.elapsed() < Duration::from_secs(5), "the send waited {:?} for a CLI that had already exited", start.elapsed());
}

#[test]
fn a_cli_refusal_is_drained_after_exit() {
    let dir = crate::backend::testdir::TestDir::new("localsend-refusal");
    let file = dir.file("photo.jpg", "x");
    // Keep stderr readable after the child is reaped to model a reader that has not caught up yet.
    let cli = dir.script(
        "localsend-cli",
        r#"#!/bin/sh
trap '' HUP
parent=$$
(
    while kill -0 "$parent" 2>/dev/null; do sleep 0.01; done
    sleep 0.1
    printf '%s\n' "error: unexpected argument '-f' found" >&2
) </dev/null &
exit 2
"#,
    );
    let limit = Duration::from_secs(5);
    let start = Instant::now();
    let result = drive(
        cli.to_str().unwrap(),
        "Clean Lemon",
        &[file.to_string_lossy().into_owned()],
        limit,
        &AtomicBool::new(false),
    );
    assert_eq!(
        result.unwrap_err(),
        "LocalSend could not start: unexpected argument '-f' found."
    );
    assert!(start.elapsed() < limit);
}
