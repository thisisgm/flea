use super::super::service::Service;
use super::*;
use std::{process::Command, sync::mpsc, time::Duration};

fn sources(inputs: [PathBuf; INPUT_COUNT]) -> Sources {
    Sources {
        inputs,
        cache: PathBuf::from("/proc/self/flea-u01-no-cache/entry"),
        fontconfig: Default::default(),
        fontconfig_overflow: Default::default(),
        omarchy: None,
        portal_cache: None,
        kde_first: false,
        diagnostics: Diagnostics::default(),
    }
}

impl Inputs {
    fn iter(&self) -> impl Iterator<Item = &Option<String>> {
        self.required.0.iter().chain(&self.optional.0)
    }

    pub(super) fn set(&mut self, at: usize, text: Option<String>) {
        if at < REQUIRED_COUNT {
            self.required.0[at] = text;
        } else {
            self.optional.0[at - REQUIRED_COUNT] = text;
        }
    }
}

impl Sources {
    pub(in crate::presentation) fn read(
        &self,
        report: impl FnMut(usize, &Path, io::Error),
    ) -> io::Result<Inputs> {
        Ok(Inputs {
            required: self.read_required().map_err(|failure| failure.error)?,
            optional: self.read_optional(report).inputs,
            fontconfig: self.stamps().fontconfig,
        })
    }
}

#[test]
fn u01_source_read_failure_stays_distinct_from_absent_font_inputs() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-u01-absent-input")
    }));
    assert_eq!(
        absent.read(|_, _, _| unreachable!()).unwrap(),
        Inputs::default()
    );
    let failed = sources(std::array::from_fn(|_| PathBuf::from("/proc/self")));
    assert_eq!(
        failed.read(|_, _, _| unreachable!()).unwrap_err().kind(),
        io::ErrorKind::InvalidInput
    );
    let (launch, failures) = failed.read_for_launch();
    assert_eq!(launch, Inputs::default());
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
fn only_the_omarchy_desktop_supplies_a_terminal_size() {
    let fixture = super::super::fixture::Fixture::new("terminal-size");
    let dirs =
        |dir| sources(std::array::from_fn(|_| fixture.path().join("absent"))).with_omarchy(dir);
    let omarchy = dirs(fixture.path().to_path_buf());
    let mut input = Inputs::default();
    let size =
        |source: &Sources, input: &Inputs| source.resolve(input, "monospace").0.fonts.terminal_px();
    assert_eq!(size(&omarchy, &input), Some(12.));
    input.set(USER_SHELL, Some("[font]\nbase-size=16".into()));
    assert_eq!(size(&omarchy, &input), Some(16.));
    assert_eq!(size(&dirs(fixture.path().join("absent")), &input), None);
    fixture.cleanup();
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
    assert!(live.optional.get(GTK_CSS).is_none() && live.optional.get(GTK_DANK).is_some());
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
    let mut input: Inputs = Inputs::default();
    input.set(
        GTK_COLOURS,
        Some(
            "@define-color window_bg_color #202326; @define-color window_fg_color #fcfcfc;".into(),
        ),
    );
    input.set(
        GTK_DANK,
        Some("@define-color accent_bg_color #c4c0ff;".into()),
    );
    input.set(
        GTK_CSS,
        Some(
            "@define-color window_bg_color #232425; @define-color accent_bg_color #ddeeff;".into(),
        ),
    );
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let want = Theme::from_text("background = '#232425'\naccent = '#ddeeff'\n");
    assert!(snapshot.theme.background == want.background);
    assert!(snapshot.theme.accent == want.accent);
    // An Omarchy colors.toml, even one naming nothing, keeps the GTK sheets out.
    input.set(OMARCHY_COLOURS, Some(String::new()));
    let (omarchy, _) = absent.resolve(&input, "monospace");
    assert!(omarchy.theme.background == Theme::from_text("").background);
}

#[test]
fn standalone_gtk_list_metadata_uses_the_muted_ink() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = Inputs::default();
    input.set(
        GTK_CSS,
        Some(
            "@define-color window_bg_color #fafafa;\n\
         @define-color window_fg_color #1e1e1e;\n\
         @define-color sidebar_bg_color #ebebeb;"
                .into(),
        ),
    );
    let (snapshot, _) = absent.resolve(&input, "monospace");
    let muted =
        Theme::parse_tokens("background = '#fafafa'\nforeground = '#1e1e1e'\nmuted = '#676767'\n")
            .0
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
    let mut input: Inputs = Inputs::default();
    input.set(OMARCHY_COLOURS, Some(omarchy.into()));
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
    for sheet in [
        "@define-color window_bg_color #fafafa;",
        "@define-color window_fg_color #242424;",
    ] {
        let mut input: Inputs = Inputs::default();
        input.set(GTK_CSS, Some(sheet.into()));
        let theme = absent.resolve(&input, "monospace").0.theme;
        let want = Theme::default();
        assert_eq!(theme.background, want.background, "{sheet}");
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
    assert_eq!(omarchy.stamps().files[GTK_SETTINGS], None);
    let elsewhere = sources(paths).with_omarchy(fixture.path().join("absent"));
    assert!(elsewhere
        .read_optional(|_, _, _| {})
        .inputs
        .get(GTK_SETTINGS)
        .is_none());
    assert_eq!(elsewhere.read_for_launch().1.len(), 1);
    fixture.cleanup();
}

#[test]
fn without_an_omarchy_shell_toml_the_gtk_font_sizes_the_text() {
    let absent = sources(std::array::from_fn(|_| {
        PathBuf::from("/proc/self/flea-absent")
    }));
    let mut input: Inputs = Inputs::default();
    input.set(
        GTK_SETTINGS,
        Some("[Settings]\ngtk-font-name=Noto Sans,  10\n".into()),
    );
    assert_eq!(absent.resolve(&input, "monospace").0.fonts.base, 13);
    input.set(THEME_SHELL, Some("[font]\nbase-size=16\n".into()));
    assert_eq!(absent.resolve(&input, "monospace").0.fonts.base, 16);
    // Either shell.toml keeps GTK out, even when the shell.toml has no size.
    input.set(THEME_SHELL, None);
    input.set(USER_SHELL, Some(String::new()));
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
    }))
    .with_omarchy(dir.to_path_buf());
    assert_eq!(one.stamps().files[3], None);
    fixture.write(&file, "one");
    let first = one.stamps();
    assert!(first.files[3].is_some());
    assert_eq!(first, one.stamps());
    fixture.write(&file, "three");
    assert_ne!(first, one.stamps());
    let inputs = one.read(|_, _, _| unreachable!()).unwrap();
    let (snapshot, failure) = one.resolve_with(
        &inputs,
        "monospace",
        None,
        || {
            let mut command = Command::new("sh");
            command.args(["-c", "exit 1"]);
            command
        },
        super::super::face::LAUNCH,
    );
    assert_eq!(snapshot.fonts.family, "monospace");
    assert_eq!(failure.unwrap().kind(), io::ErrorKind::InvalidData);
    fixture.cleanup();
}

#[path = "source_reload_tests.rs"]
mod reload;

#[test]
fn standalone_font_resolution_replaces_only_implicit_stock_families() {
    use super::super::service::FALLBACK_FAMILY;
    use super::bundled_font::BUNDLED_FAMILY;
    let fixture = super::super::fixture::Fixture::new("standalone-font");
    let standalone = sources(std::array::from_fn(|_| fixture.path().join("absent")));
    let omarchy = sources(std::array::from_fn(|_| fixture.path().join("absent")))
        .with_omarchy(fixture.path().to_path_buf());
    let resolve = |sources: &Sources, input: &Inputs, answer: Option<&str>| {
        let (snapshot, error) = sources.resolve_with(
            input,
            if sources.omarchy_dir() {
                FALLBACK_FAMILY
            } else {
                BUNDLED_FAMILY
            },
            None,
            || match answer {
                Some(family) => {
                    let mut command = Command::new("printf");
                    command.args(["%s", family]);
                    command
                }
                None => Command::new("false"),
            },
            Duration::from_secs(2),
        );
        assert_eq!(error.is_none(), answer.is_some());
        snapshot.fonts.family
    };

    let absent = Inputs::default();
    let mut explicit = Inputs::default();
    explicit.set(FONTCONFIG.start, Some(String::new()));
    for stock in [
        "DejaVu Sans Mono",
        "Liberation Mono",
        "FreeMono",
        "Nimbus Mono PS",
        "Courier 10 Pitch",
        "Noto Sans Mono",
        "Noto Mono",
        "Droid Sans Mono",
        "Bitstream Vera Sans Mono",
        "Nimbus Mono L",
        "Ubuntu Sans Mono",
        "Ubuntu Mono",
        "Adwaita Mono",
        "Cantarell",
        "MONOSPACE",
    ] {
        assert_eq!(
            resolve(&standalone, &absent, Some(stock)),
            BUNDLED_FAMILY,
            "{stock}"
        );
        assert_eq!(resolve(&standalone, &explicit, Some(stock)), stock);
        assert_eq!(resolve(&omarchy, &absent, Some(stock)), stock);
    }
    for custom in [
        "Berkeley Mono",
        "OpenMono",
        "Fira Code",
        "JetBrainsMono Nerd Font",
        "TRASH FONT Custom Mono",
        "Font Gate Mono",
    ] {
        assert_eq!(resolve(&standalone, &absent, Some(custom)), custom);
    }
    assert_eq!(resolve(&standalone, &absent, None), BUNDLED_FAMILY);
    assert_eq!(resolve(&standalone, &explicit, None), BUNDLED_FAMILY);
    assert_eq!(resolve(&omarchy, &absent, None), FALLBACK_FAMILY);
    fixture.cleanup();
}
