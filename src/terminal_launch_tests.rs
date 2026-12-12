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
    let bad = fixture.executable("bad", b"#!/bin/sh\nexit 0\n", 0o641);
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
    for terminal in [None, Some(bad.as_os_str()), Some(OsStr::new("missing"))] {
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
    fixture.script(
        XDG,
        "#!/bin/sh\n[ \"$1\" = '--print-cmd=\\0' ] || exit 1\nprintf '/fixture/ghostty\\000--working-directory=%s' \"${2#--dir=}\"\n",
    );
    let path = Some(fixture.path().as_os_str());
    let dir = fixture.dir("selected folder");
    let raw = OsStr::from_bytes(b"/literal-\xff").to_owned();
    let payload = [raw, OsString::new()];
    let launch = resolve_in(&dir, &payload, XdgExec::DashE, path, None);
    let cwd = flag_with_path("--working-directory=", &dir);
    let printed = [
        "/fixture/ghostty".into(),
        cwd,
        GHOSTTY_SINGLE_INSTANCE.into(),
    ];
    assert_eq!(&launch.argv[..3], &printed);
    assert_eq!(launch.argv[3], "-e");
    assert_eq!(&launch.argv[4..], &payload);
    assert_eq!(launch.command().get_current_dir(), Some(dir.as_path()));
    let interactive = resolve_in(&dir, &[], XdgExec::Separator, path, None);
    assert_eq!(interactive.argv, printed);
}

#[test]
fn xdg_preserves_payload_for_non_ghostty_and_adopts_printed_interactive_words() {
    let fixture = TestDir::new("terminal-non-ghostty");
    let xdg = fixture.script(
        XDG,
        "#!/bin/sh\n[ \"$1\" = '--print-cmd=\\0' ] || exit 1\nprintf '/fixture/kitty\\000--directory\\000%s' \"${2#--dir=}\"\n",
    );
    let path = Some(fixture.path().as_os_str());
    let dir = fixture.dir("selected folder");
    let launch = resolve_in(&dir, &["/work/command".into()], XdgExec::DashE, path, None);
    assert_eq!(
        launch.argv,
        [
            xdg.into_os_string(),
            flag_with_path("--dir=", &dir),
            "-e".into(),
            "/work/command".into(),
        ]
    );
    assert_eq!(launch.command().get_current_dir(), None);
    let interactive = resolve_in(&dir, &[], XdgExec::Separator, path, None);
    assert_eq!(
        interactive.argv,
        [
            OsString::from("/fixture/kitty"),
            "--directory".into(),
            dir.as_os_str().to_owned(),
        ]
    );
    assert_eq!(interactive.command().get_current_dir(), Some(dir.as_path()));
}

#[test]
fn a_non_utf8_terminal_program_is_passed_through_the_shell_as_bytes() {
    let fixture = TestDir::new("terminal-bytes");
    let raw = OsStr::from_bytes(b"term-\xff");
    let program = fixture.path().join(raw);
    fixture.executable("terminal", b"#!/bin/sh\nprintf '%s' \"$1\"\n", 0o700);
    std::fs::rename(fixture.join("terminal"), &program).unwrap();
    let launch = Launch {
        argv: vec![program.as_os_str().to_owned(), "literal '$1'".into()],
        directory: fixture.path(),
        inherit_directory: false,
    };
    let argv = launch.into_argv();
    assert_eq!(argv[0], "/bin/sh");
    assert_eq!(argv[4], fixture.path().as_os_str());
    assert_eq!(argv[5], program.as_os_str());
    let output = Command::new(&argv[0]).args(&argv[1..]).output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"literal '$1'");
}

#[test]
fn every_standard_terminal_keeps_its_directory_prefix_and_execute_delimiter() {
    type Case = (
        &'static str,
        &'static [&'static str],
        &'static [&'static str],
        &'static [&'static str],
        &'static str,
    );
    let cases: &[Case] = &[
        (
            "ghostty",
            &["--gtk-single-instance=false"],
            &["--gtk-single-instance=false"],
            &["--working-directory=/work/folder"],
            "-e",
        ),
        ("kitty", &[], &[], &["--directory", "/work/folder"], "--"),
        (
            "alacritty",
            &[],
            &[],
            &["--working-directory", "/work/folder"],
            "-e",
        ),
        (
            "foot",
            &[],
            &[],
            &["--working-directory=/work/folder"],
            "--",
        ),
        (
            "wezterm",
            &["start"],
            &["start", "--always-new-process"],
            &["--cwd", "/work/folder"],
            "--",
        ),
        (
            "konsole",
            &[],
            &["--nofork"],
            &["--workdir", "/work/folder"],
            "-e",
        ),
        ("kgx", &[], &[], &["--working-directory=/work/folder"], "--"),
        (
            "ptyxis",
            &["--new-window"],
            &["--standalone"],
            &["--working-directory", "/work/folder"],
            "--",
        ),
        (
            "gnome-terminal",
            &[],
            &["--wait"],
            &["--working-directory=/work/folder"],
            "--",
        ),
        (
            "xfce4-terminal",
            &[],
            &["--disable-server"],
            &["--working-directory=/work/folder"],
            "-x",
        ),
        ("x-terminal-emulator", &[], &[], &[], "-e"),
        ("xterm", &[], &[], &[], "-e"),
    ];
    assert_eq!(
        cases.iter().map(|case| case.0).collect::<Vec<_>>(),
        TERMINALS
    );
    let dir = Path::new("/work/folder");
    for &(name, interactive, executing, directory, delimiter) in cases {
        for payload in [&[][..], &[OsString::from("/work/command")][..]] {
            let launch = standard_launch(PathBuf::from(name), dir, payload);
            let mut words = launch.argv.iter().map(|word| word.to_str().unwrap());
            assert_eq!(words.next(), Some(name));
            let prefix = if payload.is_empty() {
                interactive
            } else {
                executing
            };
            for word in prefix {
                assert_eq!(words.next(), Some(*word), "{name}");
            }
            if name == "kgx" && !payload.is_empty() {
                let app_id = words.next().unwrap();
                assert!(app_id.starts_with("--gapplication-app-id=com.thisisgm.flea.Console.p"));
            }
            for word in directory {
                assert_eq!(words.next(), Some(*word), "{name}");
            }
            if !payload.is_empty() {
                assert_eq!(words.next(), Some(delimiter), "{name}");
                assert_eq!(words.next(), Some("/work/command"), "{name}");
            }
            assert_eq!(words.next(), None, "{name}");
            assert_eq!(
                launch.command().get_current_dir(),
                directory.is_empty().then_some(dir),
                "{name}"
            );
        }
    }
}

fn probe_failure_is_reaped_and_falls_back(name: &str, body: &str, expected: io::ErrorKind) {
    let fixture = TestDir::new(name);
    let pid_file = fixture.join("probe.pid");
    let xdg = fixture.script(
        XDG,
        &format!("#!/bin/sh\nprintf '%s\\n' \"$$\" > \"${{2#--dir=}}/probe.pid\"\n{body}\n"),
    );
    let assert_reaped = || {
        let pid = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse::<i32>()
            .unwrap();
        assert!(!Path::new("/proc").join(pid.to_string()).exists());
    };
    let directory_arg = flag_with_path("--dir=", fixture.path());
    assert_eq!(
        probe(xdg.as_os_str(), &directory_arg).unwrap_err().kind(),
        expected
    );
    assert_reaped();

    let payload = [OsString::from("literal command '$1'"), OsString::new()];
    std::fs::remove_file(&pid_file).unwrap();
    let launch = resolve_in(
        fixture.path(),
        &payload,
        XdgExec::Separator,
        Some(fixture.path().as_os_str()),
        None,
    );
    assert_eq!(
        launch.argv,
        [
            xdg.into_os_string(),
            directory_arg,
            "--".into(),
            payload[0].clone(),
            payload[1].clone(),
        ]
    );
    assert_reaped();
}

#[test]
fn a_probe_that_closes_stdout_but_keeps_running_is_killed_and_reaped() {
    probe_failure_is_reaped_and_falls_back(
        "terminal-probe-timeout",
        "exec 1>&-\nexec /usr/bin/sleep 60",
        io::ErrorKind::TimedOut,
    );
}

#[test]
fn a_probe_over_the_stdout_limit_is_killed_and_reaped() {
    let body = format!(
        "printf '%0{}d' 0\nexec /usr/bin/sleep 60",
        MAX_PROBE_OUTPUT + 1
    );
    probe_failure_is_reaped_and_falls_back(
        "terminal-probe-oversize",
        &body,
        io::ErrorKind::InvalidData,
    );
}

#[test]
fn a_probe_can_print_exactly_the_stdout_limit() {
    let fixture = TestDir::new("terminal-probe-exact-cap");
    let xdg = fixture.script(
        XDG,
        &format!("#!/bin/sh\nprintf '%0{}d' 0\n", MAX_PROBE_OUTPUT),
    );
    assert_eq!(
        probe(xdg.as_os_str(), &flag_with_path("--dir=", fixture.path()))
            .unwrap()
            .len(),
        MAX_PROBE_OUTPUT
    );
}

#[test]
fn batch_reuses_ghostty_detection_without_reusing_a_previous_payload() {
    let fixture = TestDir::new("terminal-batch-ghostty");
    fixture.script(
        XDG,
        r#"#!/bin/sh
printf '%s\n' "$2" >> "$0.probes"
printf '/fixture/ghostty\000--working-directory=%s' "${2#--dir=}"
"#,
    );
    let directory = fixture.dir("one folder");
    let mut batch = CommandBatch {
        terminal: Terminal::find(Some(fixture.path().as_os_str()), None),
        probes: HashMap::new(),
        deadline: Instant::now() + PROBE_TIMEOUT,
        ghostty: None,
    };
    for arg in [OsStr::from_bytes(b"one\xff"), OsStr::new("two ; '$1'")] {
        let payload = [
            OsString::from("/literal command"),
            arg.to_owned(),
            "".into(),
        ];
        let launch = batch.resolve(&directory, &payload);
        assert_eq!(
            &launch.argv[..4],
            [
                OsString::from("/fixture/ghostty"),
                flag_with_path("--working-directory=", &directory),
                GHOSTTY_SINGLE_INSTANCE.into(),
                "-e".into(),
            ]
        );
        assert_eq!(&launch.argv[4..], &payload);
        assert_eq!(
            launch.command().get_current_dir(),
            Some(directory.as_path())
        );
    }
    assert_eq!(
        std::fs::read_to_string(fixture.join("xdg-terminal-exec.probes")).unwrap(),
        format!("--dir={}\n", directory.display())
    );
}

#[test]
fn batch_keeps_the_known_ghostty_correction_after_the_probe_deadline() {
    let fixture = TestDir::new("terminal-spent-batch");
    fixture.script(
        XDG,
        "#!/bin/sh\nprintf 'ghostty\\000--title=custom\\000--working-directory=%s\\000-e\\000desktop-command' \"${2#--dir=}\"\n",
    );
    let mut batch = CommandBatch {
        terminal: Terminal::find(Some(fixture.path().as_os_str()), None),
        probes: HashMap::new(),
        deadline: Instant::now() + PROBE_TIMEOUT,
        ghostty: None,
    };
    let first = fixture.dir("first");
    let later = fixture.dir("later");
    let payload = [OsString::from("literal argument")];
    let initial = batch.resolve(&first, &[]);
    assert_eq!(initial.argv[1], "--title=custom");
    assert_eq!(initial.argv[2], flag_with_path(GHOSTTY_DIRECTORY, &first));
    batch.deadline = Instant::now();
    let launch = batch.resolve(&later, &payload);
    assert_eq!(
        launch.argv,
        [
            "ghostty".into(),
            "--title=custom".into(),
            flag_with_path(GHOSTTY_DIRECTORY, &later),
            GHOSTTY_SINGLE_INSTANCE.into(),
            "-e".into(),
            payload[0].clone(),
        ],
    );
    assert!(!batch.probes.contains_key(&later));
}
