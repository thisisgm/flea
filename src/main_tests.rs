use super::*;
use std::path::PathBuf;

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

#[test]
fn a_reveal_of_a_name_that_is_not_utf8_reaches_the_exact_file() {
    let raw = PathBuf::from(<std::ffi::OsStr as OsStrExt>::from_bytes(b"/d\xfe/col\xff"));
    let text = flea::bytename::path_text(&raw).into_owned();
    for target in [text.clone(), format!("file://{text}"), "file:///d%FE/col%FF".into()] {
        let (parent, path) = select_target(&target).unwrap();
        assert_eq!(path, raw, "{target:?}");
        assert_eq!(Some(parent.as_path()), raw.parent(), "{target:?}");
    }
}

#[test]
fn a_version_flag_is_stray_only_where_it_cannot_be_a_name() {
    let stray = |words: &[&str]| {
        let args: Vec<String> = std::iter::once(&"flea").chain(words).map(|word| word.to_string()).collect();
        stray_version(&args)
    };
    assert!(stray(&["--gui", "--version"]) && stray(&["--version", "--gui"]) && stray(&["--update", "--version"]));
    assert!(!stray(&["--tui", "--", "--version"]) && !stray(&["--", "--version"]));
    assert!(!stray(&["--open", "--version"]) && !stray(&["--terminal", "--version"]));
}
