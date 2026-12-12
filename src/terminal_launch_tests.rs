use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn xdg_keeps_precedence_and_both_execution_delimiters() {
    let fixture = TestDir::new("terminal-xdg");
    let xdg = fixture.script(XDG, "#!/bin/sh\nexit 1\n");
    fixture.script("xterm", "#!/bin/sh\nexit 0\n");
    let dir = fixture.dir("folder with spaces");
    let payload = [OsString::from("/literal file;name"), "".into()];
    let path = Some(fixture.path().as_os_str());
    for (exec, delimiter) in [(XdgExec::Separator, "--"), (XdgExec::DashE, "-e")] {
        let launch = resolve_in(&dir, &payload, exec, path, Some(OsStr::new("xterm")));
        assert_eq!(launch.argv[0], xdg.as_os_str());
        assert_eq!(launch.argv[1], flag_with_path("--dir=", &dir));
        assert_eq!(launch.argv[2], delimiter);
        assert_eq!(&launch.argv[3..], &payload);
    }
}

#[test]
fn user_terminal_wins_and_an_unusable_setting_yields_to_path() {
    let fixture = TestDir::new("terminal-path");
    let xterm = fixture.script("xterm", "#!/bin/sh\nexit 0\n");
    let ghostty = fixture.script("ghostty", "#!/bin/sh\nexit 0\n");
    fixture.file("bad", "#!/bin/sh\nexit 0\n");
    let dir = fixture.dir("working directory");
    let payload = [OsString::from("/absolute command")];
    let path = Some(fixture.path().as_os_str());
    let explicit = resolve_in(
        &dir,
        &payload,
        XdgExec::Separator,
        path,
        Some(xterm.as_os_str()),
    );
    assert_eq!(
        explicit.argv,
        [xterm.into_os_string(), "-e".into(), payload[0].clone()]
    );
    assert_eq!(explicit.command().get_current_dir(), Some(dir.as_path()));
    for terminal in [None, Some(OsStr::new("bad")), Some(OsStr::new("missing"))] {
        let launch = resolve_in(&dir, &payload, XdgExec::Separator, path, terminal);
        assert_eq!(launch.argv[0], ghostty.as_os_str());
        assert_eq!(launch.argv[1], GHOSTTY_SINGLE_INSTANCE);
        assert_eq!(launch.argv[2], flag_with_path("--working-directory=", &dir));
        assert_eq!(launch.argv[3], "-e");
        assert_eq!(launch.argv[4], payload[0]);
    }
}

#[test]
fn xdg_ghostty_fix_precedes_the_command_and_keeps_its_literal_arguments() {
    let fixture = TestDir::new("terminal-ghostty");
    fixture.script(XDG, "#!/bin/sh\n[ \"$1\" = '--print-cmd=\\0' ] || exit 1\nshift 2\nprintf '%s' /fixture/ghostty\nfor arg do printf '\\000%s' \"$arg\"; done\n");
    let path = Some(fixture.path().as_os_str());
    let dir = fixture.dir("selected folder");
    let raw = OsStr::from_bytes(b"/literal-\xff").to_owned();
    let payload = [raw, OsString::new()];
    let launch = resolve_in(&dir, &payload, XdgExec::DashE, path, None);
    assert_eq!(
        &launch.argv[..3],
        ["/fixture/ghostty", GHOSTTY_SINGLE_INSTANCE, "-e"]
    );
    assert_eq!(&launch.argv[3..], &payload);
    assert_eq!(launch.command().get_current_dir(), Some(dir.as_path()));
    let interactive = resolve_in(&dir, &[], XdgExec::Separator, path, None);
    assert_eq!(
        interactive.argv,
        ["/fixture/ghostty", GHOSTTY_SINGLE_INSTANCE]
    );
}
