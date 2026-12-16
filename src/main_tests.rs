use super::*;

#[test]
fn only_a_dumb_terminal_is_refused() {
    assert!(dumb_terminal(Some("dumb".as_ref())));
    for term in [
        Some("xterm-256color"),
        Some("linux"),
        Some("vt100"),
        Some(""),
        None,
    ] {
        assert!(!dumb_terminal(term.map(std::ffi::OsStr::new)), "{term:?}");
    }
}

#[test]
fn a_path_named_flash_still_opens() {
    let bare = ["flea".to_string(), "flash".to_string()];
    assert!(
        !flash_picker(&bare),
        "a bare flash is a path, not the picker"
    );
    let picker = [
        "flea".to_string(),
        "flash".to_string(),
        "choose".to_string(),
    ];
    assert!(flash_picker(&picker), "flash choose runs the picker");
}
