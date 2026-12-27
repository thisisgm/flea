use super::*;

#[test]
fn overlapping_open_keeps_a_newer_failure_visible() {
    check_open_failure("separate");
}

#[test]
fn one_poll_keeps_the_failure_from_two_finished_opens() {
    check_open_failure("same");
}

fn check_open_failure(drain: &str) {
    use crate::open::scope_tests::{assert_scope_child, scope_child};

    let fixture = TestDir::new("tui-overlapping-open");
    fixture.file("notes.txt", "plain text");
    fixture.script("refused.sh", "#!/bin/sh\nexit 1\n");
    assert!(Command::new("mkfifo")
        .arg(fixture.join("gate"))
        .status()
        .unwrap()
        .success());
    fixture.script(
        "gio",
        r#"#!/bin/bash
root=${FLEA_TEST_SCOPE_ROOT:?}
exec 3<>"$root/gate"
touch "$root/gio.started"
IFS= read -r -t 15 reply <&3 && [ "$reply" = go ]
"#,
    );
    let output = scope_child(&fixture, "tui::launch::tests::open_errors::overlapping_open_child")
        .env("FLEA_NO_SYSTEMD_SCOPE", "1")
        .env("FLEA_TEST_OPEN_DRAIN", drain)
        .output()
        .unwrap();
    assert_scope_child(output);
}

#[test]
fn overlapping_open_child() {
    let Some(root) = crate::open::scope_tests::scope_root() else { return };
    let same_poll = std::env::var("FLEA_TEST_OPEN_DRAIN").unwrap() == "same";
    let mut gate = OpenOptions::new().read(true).write(true).open(root.join("gate")).unwrap();
    let mut model = Model::new(root.clone(), &Json::Null);
    model.i18n = crate::i18n::test_catalogs::english();

    // Queue the refusal first in the same-poll case so poll reads it before the successful handoff.
    if same_poll {
        open(&mut model, root.join("refused.sh")).unwrap();
    }
    open(&mut model, root.join("notes.txt")).unwrap();
    wait_until(|| root.join("gio.started").is_file().then_some(()));
    if !same_poll {
        open(&mut model, root.join("refused.sh")).unwrap();
        wait_until(|| model.pending_launches.0[1].worker.is_finished().then_some(()));
        poll(&mut model);
        assert!(model.pending_launches.running());
        assert!(model.error.contains("refused.sh is a program."), "{}", model.error);
    }

    gate.write_all(b"go\n").unwrap();
    wait_until(|| model.pending_launches.0.iter().all(|job| job.worker.is_finished()).then_some(()));
    poll(&mut model);
    assert!(!model.pending_launches.running());
    assert!(model.error.contains("refused.sh is a program."), "lost the refusal after success: {:?}", model.error);
}
