use super::super::service::Service;
use super::*;
use std::{process::Command, sync::mpsc, time::Duration};

fn sources(inputs: [PathBuf; INPUT_COUNT]) -> Sources {
    Sources {
        inputs,
        cache: PathBuf::from("/proc/self/flea-u01-no-cache/entry"),
        omarchy: None,
    }
}

#[test]
fn u01_source_read_failure_stays_distinct_from_absent_font_inputs() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-u01-absent-input")
    }));
    assert_eq!(
        absent.read(|_, _, _| unreachable!()).unwrap(),
        std::array::from_fn(|_| None)
    );
    let failed = sources(std::array::from_fn(|_| PathBuf::from("/proc/self")));
    assert_eq!(
        failed.read(|_, _, _| unreachable!()).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    let (launch, failures) = failed.read_for_launch();
    assert_eq!(launch, std::array::from_fn(|_| None));
    assert_eq!(failures.len(), INPUT_COUNT);
    let valid = sources(std::array::from_fn(|_| PathBuf::from("/proc/self/status")));
    assert!(valid
        .read(|_, _, _| unreachable!())
        .unwrap()
        .iter()
        .all(|value| value.as_ref().is_some_and(|text| !text.is_empty())));
}

#[test]
fn the_omarchy_gate_is_the_folder_the_theme_is_read_from() {
    let sources = Sources::from_dirs(
        PathBuf::from("/home/u"),
        PathBuf::from("/home/u/.config"),
        PathBuf::from("/var/xdg-state"),
    );
    assert_eq!(
        sources.omarchy,
        Some(PathBuf::from("/home/u/.local/state/omarchy"))
    );
    assert!(sources.inputs[OMARCHY_COLOURS].starts_with(sources.omarchy.as_ref().unwrap()));
}

#[test]
fn on_omarchy_the_gtk_sheets_are_never_read() {
    let fixture = super::super::fixture::Fixture::new("gtk-sheet");
    let sheet = fixture.path().join("dank-colors.css");
    fixture.write(&sheet, "@define-color accent_bg_color #c4c0ff;");
    let paths: [PathBuf; INPUT_COUNT] = std::array::from_fn(|at| match at {
        // A directory fails a regular-file read, as an oversized or unreadable sheet does.
        GTK_CSS => PathBuf::from("/proc/self"),
        GTK_DANK => sheet.clone(),
        _ => PathBuf::from("/proc/self/flea-absent"),
    });
    let omarchy = sources(paths.clone()).with_omarchy(fixture.path().to_path_buf());
    // Neither a broken sheet nor a theme swap's missing colors.toml reaches the GTK colours.
    let read = omarchy
        .read(|_, _, _| unreachable!())
        .expect("a broken sheet never holds back Omarchy");
    assert!(read.iter().all(Option::is_none));
    assert!(omarchy.read_for_launch().1.is_empty());
    let elsewhere = sources(paths).with_omarchy(fixture.path().join("absent"));
    let mut reported = Vec::new();
    let live = elsewhere
        .read(|at, path, error| reported.push((at, path.to_path_buf(), error.kind())))
        .unwrap();
    assert_eq!(
        reported,
        [(
            GTK_CSS,
            PathBuf::from("/proc/self"),
            io::ErrorKind::InvalidInput
        )]
    );
    assert!(live[GTK_CSS].is_none() && live[GTK_DANK].is_some());
    let (launch, failures) = elsewhere.read_for_launch();
    assert_eq!(launch, live);
    assert_eq!(failures.len(), 1);
    fixture.cleanup();
}

#[test]
fn without_an_omarchy_theme_gtk_css_overrides_the_auxiliary_sheets() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = std::array::from_fn(|_| None);
    input[GTK_COLOURS] = Some(
        "@define-color window_bg_color #202326; @define-color accent_bg_color #3daee9;".into(),
    );
    input[GTK_DANK] = Some("@define-color accent_bg_color #c4c0ff;".into());
    input[GTK_CSS] = Some(
        "@define-color window_bg_color #232425; @define-color accent_bg_color #ddeeff;".into(),
    );
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let want = Theme::from_text("background = '#232425'\naccent = '#ddeeff'\n");
    assert!(snapshot.theme.background == want.background);
    assert!(snapshot.theme.accent == want.accent);
    // An Omarchy colors.toml, even one naming nothing, keeps the GTK sheets out.
    input[OMARCHY_COLOURS] = Some(String::new());
    let (omarchy, _) = absent.resolve(&input, "monospace");
    assert!(omarchy.theme.background == Theme::from_text("").background);
}

#[test]
fn standalone_gtk_list_metadata_uses_the_muted_ink() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = std::array::from_fn(|_| None);
    input[GTK_CSS] = Some(
        "@define-color window_bg_color #fafafa;\n\
         @define-color window_fg_color #1e1e1e;\n\
         @define-color sidebar_bg_color #ebebeb;"
            .into(),
    );
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let muted =
        Theme::from_text("background = '#fafafa'\nforeground = '#1e1e1e'\nmuted = '#676767'\n")
            .muted;
    assert_eq!(snapshot.theme.muted, muted);
    assert_eq!(snapshot.theme.metadata, muted);
    assert_eq!(
        (snapshot.theme.metadata_frame, snapshot.theme.gutter),
        (muted, muted)
    );
}

#[test]
fn omarchy_keeps_its_metadata_and_gutter_inks() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let omarchy = "background = '#242424'\nforeground = '#ffffff'\nmuted = '#888888'\n";
    let mut input: Inputs = std::array::from_fn(|_| None);
    input[OMARCHY_COLOURS] = Some(omarchy.into());
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let want = Theme::from_text(omarchy);
    assert_eq!(snapshot.theme.metadata, want.metadata);
    assert_eq!(snapshot.theme.metadata_frame, want.metadata_frame);
    assert_eq!(snapshot.theme.gutter, want.gutter);
}

#[test]
fn standalone_gtk_needs_both_colours_to_replace_fallback_inks() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    for (sheet, fallback) in [
        (
            "@define-color window_bg_color #fafafa;",
            "background = '#fafafa'\n",
        ),
        (
            "@define-color window_fg_color #242424;",
            "foreground = '#242424'\n",
        ),
    ] {
        let mut input: Inputs = std::array::from_fn(|_| None);
        input[GTK_CSS] = Some(sheet.into());
        let theme = absent.resolve(&input, "monospace").0.theme;
        let want = Theme::from_text(fallback);
        assert_eq!(theme.metadata, want.metadata, "{sheet}");
        assert_eq!(theme.metadata_frame, want.metadata_frame, "{sheet}");
        assert_eq!(theme.gutter, want.gutter, "{sheet}");
    }
}

#[test]
fn on_omarchy_gtk_settings_are_never_read() {
    let fixture = super::super::fixture::Fixture::new("gtk-settings");
    // A directory fails a regular-file read, as an oversized or unreadable file does.
    let paths: [PathBuf; INPUT_COUNT] = std::array::from_fn(|at| match at {
        GTK_SETTINGS => PathBuf::from("/proc/self"),
        _ => PathBuf::from("/proc/self/flea-absent"),
    });
    let omarchy = sources(paths.clone()).with_omarchy(fixture.path().to_path_buf());
    // Neither a broken settings.ini nor a theme swap's missing shell.toml reaches GTK's font.
    let read = omarchy
        .read(|_, _, _| unreachable!())
        .expect("a broken settings.ini never holds back Omarchy");
    assert!(read.iter().all(Option::is_none));
    assert!(omarchy.read_for_launch().1.is_empty());
    assert_eq!(omarchy.stamps()[GTK_SETTINGS], None);
    let elsewhere = sources(paths).with_omarchy(fixture.path().join("absent"));
    assert!(elsewhere.read(|_, _, _| {}).unwrap()[GTK_SETTINGS].is_none());
    assert_eq!(elsewhere.read_for_launch().1.len(), 1);
    fixture.cleanup();
}

#[test]
fn without_an_omarchy_shell_toml_the_gtk_font_sizes_the_text() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = std::array::from_fn(|_| None);
    input[GTK_SETTINGS] = Some("[Settings]\ngtk-font-name=Noto Sans,  10\n".into());
    assert_eq!(absent.resolve(&input, "monospace").0.fonts.base, 13);
    input[THEME_SHELL] = Some("[font]\nbase-size=16\n".into());
    assert_eq!(absent.resolve(&input, "monospace").0.fonts.base, 16);
    // Either shell.toml keeps GTK out, even when the shell.toml has no size.
    input[THEME_SHELL] = None;
    input[USER_SHELL] = Some(String::new());
    assert_eq!(absent.resolve(&input, "monospace").0.fonts.base, 12);
}

#[test]
fn u01_a_failed_probe_keeps_the_fallback_family_and_a_stamp_moves_only_with_the_input() {
    let fixture = super::super::fixture::Fixture::new("stamp");
    let dir = fixture.path();
    let file = dir.join("fonts.conf");
    let one = sources(std::array::from_fn(|at| {
        if at == 3 {
            file.clone()
        } else {
            dir.join("absent")
        }
    }));
    assert_eq!(one.stamps()[3], None);
    fixture.write(&file, "one");
    let first = one.stamps();
    assert!(first[3].is_some());
    assert_eq!(first, one.stamps());
    fixture.write(&file, "three");
    assert_ne!(first, one.stamps());
    let inputs = one.read(|_, _, _| unreachable!()).unwrap();
    let (snapshot, failure) = one.resolve_with(
        &inputs,
        "monospace",
        || {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "exit 1"]);
            command
        },
        super::super::face::LAUNCH,
    );
    assert_eq!(snapshot.fonts.family, "monospace");
    assert_eq!(failure.unwrap().kind(), io::ErrorKind::InvalidData);
    fixture.cleanup();
}

#[test]
fn an_oversized_gtk_stylesheet_does_not_block_live_font_updates() {
    const CHILD: &str = "FLEA_GUI_OVERSIZED_GTK_CHILD";
    const BEFORE_REWRITE: &str = "gtk.css has not been rewritten since its first refusal";
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var(CHILD).as_deref() != Ok(name) {
        let output = Command::new("timeout")
            .arg("60s")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, name)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        let refusals = |log: &str| {
            log.lines()
                .filter(|line| {
                    line.starts_with("flea-gui: presentation input: ")
                        && line.ends_with("/gtk.css: presentation input exceeds 64 KiB")
                })
                .count()
        };
        let (before, _) = stderr.split_once(BEFORE_REWRITE).unwrap();
        assert_eq!(refusals(before), 1, "{stderr}");
        assert_eq!(refusals(&stderr), 2, "{stderr}");
        return;
    }

    let fixture = crate::presentation::fixture::Fixture::new("oversized-gtk");
    let dir = fixture.path();
    let sheet = dir.join("gtk.css");
    let settings = dir.join("settings.ini");
    fixture.write(&sheet, "@define-color window_bg_color #223344;");
    fixture.write(&settings, "[Settings]\ngtk-font-name=Noto Sans 10\n");
    let inputs = std::array::from_fn(|at| match at {
        GTK_CSS => sheet.clone(),
        GTK_SETTINGS => settings.clone(),
        _ => dir.join("absent"),
    });
    let (service, initial) = Service::start_with(
        Sources::at(inputs, dir.join("fc-match")),
        Duration::from_millis(50),
        || {},
    );
    assert!(initial.parsed.0);
    assert_eq!(initial.fonts.base, 13);
    let reader = service.subscribe();
    reader.try_recv().unwrap();
    let (forward, published) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(snapshot) = reader.recv_blocking() {
            if forward.send(snapshot).is_err() {
                break;
            }
        }
    });

    let update_font = |size| {
        fixture.write(
            &settings,
            format!("[Settings]\ngtk-font-name=Noto Sans {size}px\n"),
        );
        let updated = published
            .recv_timeout(Duration::from_secs(10))
            .expect("an oversized GTK stylesheet blocked a font update");
        assert_eq!(updated.fonts.base, size);
        assert!(updated.theme.background == initial.theme.background);
    };
    fixture.write(&sheet, " ".repeat(INPUT_CAP + 1));
    update_font(18);
    update_font(20);
    update_font(22);
    eprintln!("{BEFORE_REWRITE}");
    fixture.write(&sheet, " ".repeat(INPUT_CAP + 2));
    update_font(24);
    drop(service);
    fixture.cleanup();
}

#[test]
fn a_recovered_gtk_input_logs_a_recurring_symlink_loop() {
    const CHILD: &str = "FLEA_GUI_GTK_SYMLINK_LOOP_CHILD";
    const RECOVERED: &str = "settings.ini recovered from a symlink loop";
    let thread = std::thread::current();
    let name = thread.name().unwrap();
    if std::env::var(CHILD).as_deref() != Ok(name) {
        let output = Command::new("timeout")
            .arg("60s")
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, name)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}\n{stderr}"
        );
        let refusals = |log: &str| {
            log.lines()
                .filter(|line| {
                    line.starts_with("flea-gui: presentation input: ")
                        && line.contains("/settings.ini: ")
                })
                .count()
        };
        let (before, _) = stderr.split_once(RECOVERED).unwrap();
        assert_eq!(refusals(before), 1, "{stderr}");
        assert_eq!(refusals(&stderr), 2, "{stderr}");
        return;
    }

    let fixture = crate::presentation::fixture::Fixture::new("gtk-symlink-loop");
    let dir = fixture.path();
    let settings = dir.join("settings.ini");
    let next = dir.join("next.ini");
    fixture.write(&settings, "[Settings]\ngtk-font-name=Noto Sans 18px\n");
    let sources = sources(std::array::from_fn(|at| match at {
        GTK_SETTINGS => settings.clone(),
        _ => dir.join("absent"),
    }));
    let (service, initial) = Service::start_with(sources, Duration::from_millis(50), || {});
    assert_eq!(initial.fonts.base, 18);
    let reader = service.subscribe();
    reader.try_recv().unwrap();

    let refuse = || {
        fixture.check(&next).unwrap();
        std::os::unix::fs::symlink("settings.ini", &next).unwrap();
        std::fs::rename(&next, &settings).unwrap();
        assert!(std::fs::metadata(&settings).is_err());
        assert_eq!(reader.recv_blocking().unwrap().fonts.base, 12);
    };
    refuse();
    fixture.write(&next, "[Settings]\ngtk-font-name=Noto Sans 20px\n");
    std::fs::rename(&next, &settings).unwrap();
    assert_eq!(reader.recv_blocking().unwrap().fonts.base, 20);
    eprintln!("{RECOVERED}");
    refuse();
    drop(service);
    fixture.cleanup();
}
