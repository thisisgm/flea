use super::edit_names;
use crate::presentation::fixture::Fixture;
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
            "#!/bin/sh\n[ \"$1\" = -e ] || exit 2\nshift\nexec \"$@\"\n",
        );
        fixture.executable(&terminal);
        fixture.mkdir(&fixture.path().join("batch folder"));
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
}
