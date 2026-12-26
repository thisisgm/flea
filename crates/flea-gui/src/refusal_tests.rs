use super::{end, EndOnPanic, PANICKED};
use std::process::{Command, Output};

const CHILD: &str = "FLEA_GUI_REFUSAL_CHILD";
const HANDLER_RAN: &str = "refusal regression: an exit handler ran";

unsafe extern "C" {
    fn atexit(handler: extern "C" fn()) -> i32;
}

extern "C" fn handler() {
    eprintln!("{HANDLER_RAN}");
}

/// Makes this process say so when it ends through its exit handlers.
pub(crate) fn report_exit_handlers() {
    // SAFETY: `handler` is a plain function that lives as long as the process.
    assert_eq!(unsafe { atexit(handler) }, 0);
}

fn child(test: &str) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap()
}

#[test]
fn a_refusal_keeps_its_status_and_words_and_runs_no_exit_handler() {
    if std::env::var_os(CHILD).is_some() {
        report_exit_handlers();
        print!("unfinished line");
        end(2);
    }
    let output =
        child("refusal::tests::a_refusal_keeps_its_status_and_words_and_runs_no_exit_handler");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.ends_with(b"unfinished line"), "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains(HANDLER_RAN),
        "{output:?}"
    );
}

#[test]
fn a_panic_drops_what_main_holds_and_runs_no_exit_handler() {
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            eprintln!("held value dropped");
        }
    }
    if std::env::var_os(CHILD).is_some() {
        report_exit_handlers();
        let _ending = EndOnPanic;
        let _held = Held;
        panic!("no display");
    }
    let output = child("refusal::tests::a_panic_drops_what_main_holds_and_runs_no_exit_handler");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(PANICKED), "{stderr}");
    assert!(stderr.contains("no display"), "{stderr}");
    assert!(stderr.contains("held value dropped"), "{stderr}");
    assert!(!stderr.contains(HANDLER_RAN), "{stderr}");
}
