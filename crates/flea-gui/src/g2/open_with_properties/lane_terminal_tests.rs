use super::edit_names;
use crate::presentation::fixture::Fixture;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn edit_names_uses_the_session_terminal_and_batch_directory() {
    const ROOT: &str = "FLEA_TEST_BULK_EDITOR_ROOT";
    const TERMINAL: &str = "flea-test-terminal";
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        let fixture = Fixture::new("bulk-editor-terminal");
        let bin = fixture.path().join("bin");
        let terminal = bin.join(TERMINAL);
        fixture.write(
            &terminal,
            r#"#!/bin/sh
[ "$1" = -e ] || exit 2
printf '%s\n' "$1" > "$FLEA_TEST_BULK_EDITOR_ROOT/terminal-invocation" || exit 3
shift
exec "$@"
"#,
        );
        fixture.executable(&terminal);
        fixture.mkdir(&fixture.path().join("batch folder"));
        // Re-exec to isolate PATH and TERMINAL changes from parallel tests.
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "g2::open_with_properties::lane::terminal_tests::edit_names_uses_the_session_terminal_and_batch_directory",
            ])
            .env(ROOT, fixture.path())
            .env("PATH", bin)
            .env("TERMINAL", TERMINAL)
            .output();
        fixture.cleanup();
        let output = output.unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    };
    let fixture = Fixture::open(root).unwrap();
    let folder = fixture.path().join("batch folder");
    let folder = folder.to_str().unwrap();
    let text = edit_names(
        fixture.path().to_str().unwrap(),
        folder,
        Some("/bin/pwd >"),
        &["old.txt".into()],
    )
    .unwrap();
    assert_eq!(text.trim_end(), folder);
    let invocation = fs::read_to_string(fixture.path().join("terminal-invocation"))
        .expect("fake terminal did not record its invocation");
    assert_eq!(invocation, "-e\n");
}
