use super::Diagnostics;
use crate::presentation::{fixture::Fixture, Service};
use std::{env, process::Command};

const CHILD: &str = "FLEA_DIAGNOSTICS_TEST_CHILD";

fn capture_stderr(test: &str, fixture: Fixture) -> String {
    let (_, module) = module_path!().split_once("::").unwrap();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env_clear()
        .env(CHILD, "1")
        .env("HOME", fixture.path())
        .env("PATH", fixture.path())
        .output();
    fixture.cleanup();
    let output = output.unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("running 1 test"), "{stdout}");
    stderr
}

#[test]
fn pending_diagnostics_flush_in_order_and_drop_silently() {
    if env::var_os(CHILD).is_some() {
        let abandoned = Diagnostics::pending();
        abandoned.report(format_args!("abandoned"));
        drop(abandoned);

        let diagnostics = Diagnostics::pending();
        diagnostics.report(format_args!("first"));
        diagnostics.report(format_args!("second"));
        eprintln!("before publish");
        diagnostics.publish();
        eprintln!("after publish");
        diagnostics.report(format_args!("live"));
        return;
    }

    let stderr = capture_stderr(
        "pending_diagnostics_flush_in_order_and_drop_silently",
        Fixture::new("pending-diagnostics"),
    );
    assert_eq!(
        stderr,
        "before publish\nfirst\nsecond\nafter publish\nlive\n"
    );
}

#[test]
fn prepared_diagnostics_publish_only_at_start() {
    if env::var_os(CHILD).is_some() {
        let abandoned = Service::prepare();
        eprintln!("before drop");
        drop(abandoned);
        eprintln!("after drop");

        let prepared = Service::prepare();
        eprintln!("before start");
        drop(prepared.start());
        eprintln!("after start");
        return;
    }

    let fixture = Fixture::new("prepared-diagnostics");
    // Omarchy skips the portal, and the fixture PATH has no fc-match.
    fixture.mkdir(&fixture.path().join(".local/state/omarchy"));
    let stderr = capture_stderr("prepared_diagnostics_publish_only_at_start", fixture);
    assert_eq!(
        stderr,
        concat!(
            "before drop\nafter drop\nbefore start\n",
            "flea-gui: presentation font probe: No such file or directory (os error 2)\n",
            "after start\n",
        ),
    );
}
