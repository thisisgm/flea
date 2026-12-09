use super::*;
use std::process::Command;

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
    assert_eq!(absent.read().unwrap(), std::array::from_fn(|_| None));
    let failed = sources(std::array::from_fn(|_| PathBuf::from("/proc/self")));
    assert_eq!(
        failed.read().unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    let (launch, failures) = failed.read_for_launch();
    assert_eq!(launch, std::array::from_fn(|_| None));
    assert_eq!(failures.len(), INPUT_COUNT);
    let valid = sources(std::array::from_fn(|_| PathBuf::from("/proc/self/status")));
    assert!(valid
        .read()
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
    assert!(sources.inputs[0].starts_with(sources.omarchy.as_ref().unwrap()));
}

#[test]
fn on_omarchy_the_gtk_sheets_are_never_read() {
    let fixture = super::super::fixture::Fixture::new("gtk-sheet");
    let sheet = fixture.path().join("dank-colors.css");
    fixture.write(&sheet, "@define-color accent_bg_color #c4c0ff;");
    let paths: [PathBuf; INPUT_COUNT] = std::array::from_fn(|at| match at {
        // A directory fails a regular-file read, as an oversized or unreadable sheet does.
        7 => PathBuf::from("/proc/self"),
        9 => sheet.clone(),
        _ => PathBuf::from("/proc/self/flea-absent"),
    });
    let omarchy = sources(paths.clone()).with_omarchy(fixture.path().to_path_buf());
    // Neither a broken sheet nor a theme swap's missing colors.toml reaches the GTK colours.
    let read = omarchy
        .read()
        .expect("a broken sheet never holds back Omarchy");
    assert!(read.iter().all(Option::is_none));
    assert!(omarchy.read_for_launch().1.is_empty());
    // Without Omarchy the sheets are live, so a broken one keeps the last snapshot.
    let elsewhere = sources(paths).with_omarchy(fixture.path().join("absent"));
    assert!(elsewhere.read().is_err());
    let (launch, failures) = elsewhere.read_for_launch();
    assert!(launch[9].is_some() && failures.len() == 1);
    fixture.cleanup();
}

#[test]
fn without_an_omarchy_theme_the_gtk_sheets_paint_and_dms_wins() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = std::array::from_fn(|_| None);
    input[8] = Some(
        "@define-color theme_bg_color_breeze #202326;\n@define-color accent_color_breeze #3daee9;"
            .into(),
    );
    input[9] = Some("@define-color accent_bg_color #c4c0ff;".into());
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let want = Theme::from_text("background = '#202326'\naccent = '#c4c0ff'\n");
    assert!(snapshot.theme.background == want.background);
    assert!(snapshot.theme.accent == want.accent);
    // An Omarchy colors.toml, even one naming nothing, keeps the GTK sheets out.
    input[0] = Some(String::new());
    let (omarchy, _) = absent.resolve(&input, "monospace");
    assert!(omarchy.theme.background == Theme::from_text("").background);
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
        .read()
        .expect("a broken settings.ini never holds back Omarchy");
    assert!(read.iter().all(Option::is_none));
    assert!(omarchy.read_for_launch().1.is_empty());
    assert_eq!(omarchy.stamps()[GTK_SETTINGS], None);
    // Without Omarchy the settings are live, so a broken file keeps the last snapshot.
    let elsewhere = sources(paths).with_omarchy(fixture.path().join("absent"));
    assert!(elsewhere.read().is_err());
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
    // An Omarchy shell.toml, even one naming no size, keeps GTK's font out.
    input[2] = Some(String::new());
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
    let inputs = one.read().unwrap();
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
