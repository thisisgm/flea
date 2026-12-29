use super::{bundled_font, diagnostics::Diagnostics, Fonts};
use crate::palette::{ParsedTheme, Theme};
use crate::window::window_controls::Layout;
use files::{FontconfigPaths, FONTCONFIG_DROPIN_CAP};
use flea::desktop_theme::{self, Desktop, PortalAppearance};
use gpui::App;
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub theme: Theme,
    pub parsed: ParsedTheme,
    pub fonts: Fonts,
    /// The header button order GTK names, for a window the desktop leaves to frame itself.
    pub buttons: Layout,
}

impl Snapshot {
    pub fn install(&self, cx: &mut App) {
        cx.set_global(self.theme);
        cx.set_global(self.parsed);
        bundled_font::ensure_installed(cx, &self.fonts.family);
        cx.set_global(self.fonts.clone());
        cx.set_global(self.buttons);
    }
}

pub(super) const INPUT_COUNT: usize = 16;
#[cfg(test)]
pub(super) const LEGACY_INPUT_COUNT: usize = 11;
const OMARCHY_COLOURS: usize = 0;
const THEME_SHELL: usize = 1;
const USER_SHELL: usize = 2;
const FONTCONFIG: std::ops::Range<usize> = 3..5;
const OPAQUE: usize = 5;
const GLASSY: usize = 6;
pub(super) const GTK_CSS: usize = 7;
const GTK_COLOURS: usize = 8;
const GTK_DANK: usize = 9;
pub(super) const GTK_SETTINGS: usize = 10;
const USER_COLORS: usize = 11;
const KDE_GLOBALS: usize = 12;
const GTK3_CSS: usize = 13;
const GTK3_COLORS: usize = 14;
const GTK3_SETTINGS: usize = 15;
pub(super) const REQUIRED_COUNT: usize = GTK_CSS;
const OPTIONAL_COUNT: usize = INPUT_COUNT - REQUIRED_COUNT;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RequiredInputs([Option<String>; REQUIRED_COUNT]);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct OptionalInputs([Option<String>; OPTIONAL_COUNT]);

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Inputs {
    pub required: RequiredInputs,
    pub optional: OptionalInputs,
    pub fontconfig: FontconfigScan,
}

impl OptionalInputs {
    fn get(&self, at: usize) -> &Option<String> {
        &self.0[at - REQUIRED_COUNT]
    }
}

pub(super) struct OptionalOutcome {
    pub inputs: OptionalInputs,
    pub had_failure: bool,
}

#[derive(Debug)]
pub(super) struct RequiredFailure {
    pub at: usize,
    pub error: io::Error,
}
/// The most bytes one input may hold; a larger file is refused, never cut.
pub(super) const INPUT_CAP: usize = 65536;
pub(super) type FileStamp = (u64, u64, u64, i64, i64, i64, i64, u32);
pub(super) type Stamp = Option<FileStamp>;
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub(super) struct FontconfigStamps {
    files: Vec<(PathBuf, FileStamp)>,
    dropin_dirs: Vec<Stamp>,
    system_files: Vec<(PathBuf, FileStamp)>,
    system_dropin_dirs: Vec<Stamp>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FontconfigScan {
    pub stamps: FontconfigStamps,
    pub links: Vec<PathBuf>,
    pub overflow: bool,
}

#[derive(Debug, PartialEq)]
pub(super) struct Stamps {
    pub files: [Stamp; INPUT_COUNT],
    pub fontconfig: FontconfigScan,
}

/// Presentation input paths and caches.
pub(super) struct Sources {
    inputs: [PathBuf; INPUT_COUNT],
    cache: PathBuf,
    fontconfig: FontconfigPaths,
    fontconfig_overflow: std::sync::atomic::AtomicBool,
    // The state folder keeps GTK inputs inactive even while Omarchy swaps themes.
    omarchy: Option<PathBuf>,
    portal_cache: Option<PathBuf>,
    kde_first: bool,
    pub(super) diagnostics: Diagnostics,
}

impl Sources {
    #[cfg(test)]
    pub fn at(inputs: [PathBuf; LEGACY_INPUT_COUNT], cache: PathBuf) -> Self {
        Self {
            inputs: std::array::from_fn(|at| inputs.get(at).cloned().unwrap_or_default()),
            cache,
            fontconfig: Default::default(),
            fontconfig_overflow: Default::default(),
            omarchy: None,
            portal_cache: None,
            kde_first: false,
            diagnostics: Diagnostics::default(),
        }
    }

    #[cfg(test)]
    pub fn with_omarchy(mut self, dir: PathBuf) -> Self {
        self.omarchy = Some(dir);
        self
    }

    pub(super) fn omarchy_dir(&self) -> bool {
        self.omarchy.as_deref().is_some_and(Path::is_dir)
    }

    pub(super) fn portal_path(&self) -> Option<&Path> {
        self.portal_cache.as_deref().filter(|_| !self.omarchy_dir())
    }

    /// GTK inputs are active only without an Omarchy install.
    fn active(at: usize, omarchy_dir: bool) -> bool {
        at < GTK_CSS || !omarchy_dir
    }

    pub fn current() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"));
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"));
        let mut sources = Self::from_dirs(home, config, state);
        sources.fontconfig.set_system_defaults();
        sources.fontconfig.override_file = std::env::var_os("FONTCONFIG_FILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        sources.fontconfig.override_path_set =
            std::env::var_os("FONTCONFIG_PATH").is_some_and(|value| !value.is_empty());
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        sources.kde_first = desktop_theme::is_kde(&desktop);
        sources
    }

    /// The inputs under these home, config and state folders, so a test needs no process environment.
    pub(super) fn from_dirs(home: PathBuf, config: PathBuf, state: PathBuf) -> Self {
        let theme = home.join(".local/state/omarchy/current/theme");
        Self {
            inputs: [
                theme.join("colors.toml"),
                theme.join("shell.toml"),
                home.join(".config/omarchy/shell.toml"),
                config.join("fontconfig/fonts.conf"),
                config.join("fontconfig/conf.d/50-omarchy-input-method.conf"),
                state.join("omarchy/toggles/hypr/window-opaque.lua"),
                state.join("omarchy/toggles/hypr/window-glassy.lua"),
                config.join("gtk-4.0/gtk.css"),
                config.join("gtk-4.0/colors.css"),
                config.join("gtk-4.0/dank-colors.css"),
                config.join("gtk-4.0/settings.ini"),
                config.join("flea/colors.toml"),
                config.join("kdeglobals"),
                config.join("gtk-3.0/gtk.css"),
                config.join("gtk-3.0/colors.css"),
                config.join("gtk-3.0/settings.ini"),
            ],
            cache: state.join("flea/fc-match-monospace"),
            fontconfig: FontconfigPaths::new(&home, &config),
            fontconfig_overflow: Default::default(),
            // The same HOME-based folder the theme is read from, whatever XDG_STATE_HOME says.
            omarchy: Some(home.join(".local/state/omarchy")),
            portal_cache: Some(state.join(desktop_theme::PORTAL_CACHE)),
            kde_first: false,
            diagnostics: Diagnostics::default(),
        }
    }

    pub(super) fn desktop<'a>(&self, input: &'a Inputs) -> Desktop<'a> {
        let text = |at: usize| input.optional.get(at).as_deref().unwrap_or("");
        Desktop {
            user: text(USER_COLORS),
            kde: text(KDE_GLOBALS),
            gtk4: [GTK_COLOURS, GTK_DANK, GTK_CSS].map(text),
            gtk3: [GTK3_COLORS, GTK3_CSS].map(text),
            settings: [GTK_SETTINGS, GTK3_SETTINGS].map(text),
            kde_first: self.kde_first,
        }
    }

    /// The snapshot for these inputs. A probe that fails keeps `fallback` for the family and is returned for the log.
    #[cfg(test)]
    pub fn resolve(&self, input: &Inputs, fallback: &str) -> (Snapshot, Option<io::Error>) {
        self.resolve_with(
            input,
            fallback,
            None,
            super::face::fc_match,
            super::face::LAUNCH,
        )
    }

    /// Launch-time resolution: uses the prewarmed in-process fontconfig when stock `fc-match` applies.
    pub(super) fn resolve_launch(
        &self,
        input: &Inputs,
        fallback: &str,
        portal: Option<PortalAppearance>,
    ) -> (Snapshot, Option<io::Error>) {
        self.resolve_with_runner(
            input,
            fallback,
            portal,
            super::face::fc_match,
            super::face::LAUNCH,
            super::face::probe_launch,
        )
    }

    pub(super) fn resolve_with(
        &self,
        input: &Inputs,
        fallback: &str,
        portal: Option<PortalAppearance>,
        probe: impl FnOnce() -> std::process::Command,
        deadline: std::time::Duration,
    ) -> (Snapshot, Option<io::Error>) {
        self.resolve_with_runner(
            input,
            fallback,
            portal,
            probe,
            deadline,
            super::face::probe_within,
        )
    }

    fn resolve_with_runner(
        &self,
        input: &Inputs,
        fallback: &str,
        portal: Option<PortalAppearance>,
        probe: impl FnOnce() -> std::process::Command,
        deadline: std::time::Duration,
        runner: fn(std::process::Command, std::time::Duration) -> io::Result<String>,
    ) -> (Snapshot, Option<io::Error>) {
        let required = &input.required.0;
        let text = |at: usize| required[at].as_deref().unwrap_or("");
        let omarchy = self.omarchy_dir();
        let palette = desktop_theme::resolve(
            required[OMARCHY_COLOURS].as_deref(),
            omarchy,
            &self.desktop(input),
            portal,
        );
        let (mut theme, parsed) = Theme::from_desktop_palette_with_shell(
            &palette,
            omarchy || required[OMARCHY_COLOURS].is_some(),
            text(THEME_SHELL),
            text(USER_SHELL),
        );
        theme.glass = crate::window::glass::Inputs::resolve(
            &palette.text,
            text(THEME_SHELL),
            text(USER_SHELL),
            required[OPAQUE].is_some(),
            required[GLASSY].is_some(),
        );
        let overridden =
            self.fontconfig.override_file.is_some() || self.fontconfig.override_path_set;
        let scan = &input.fontconfig;
        self.report_fontconfig_overflow(scan.overflow);
        // Probe directly when an override or a capped scan can leave inputs untracked.
        let cache = (!overridden && !scan.overflow).then_some(self.cache.as_path());
        let (matched, failure) = match super::face_cache::family_within_using(
            &required[FONTCONFIG],
            &scan.stamps,
            cache,
            probe,
            deadline,
            runner,
            &self.diagnostics,
        ) {
            Ok(family) => (Some(family), None),
            Err(error) => (None, Some(error)),
        };
        let family = bundled_font::select(
            matched,
            omarchy,
            overridden
                || scan.overflow
                || !scan.stamps.files.is_empty()
                || required[FONTCONFIG.start].is_some(),
            fallback,
        );
        let desktop_font;
        let shell = if required[THEME_SHELL].is_none() && required[USER_SHELL].is_none() {
            desktop_font = if omarchy {
                String::new()
            } else {
                [GTK_SETTINGS, GTK3_SETTINGS]
                    .into_iter()
                    .filter_map(|at| input.optional.get(at).as_deref())
                    .map(flea::desktop_font::shell_text)
                    .find(|text| !text.is_empty())
                    .unwrap_or_default()
            };
            &desktop_font
        } else {
            text(THEME_SHELL)
        };
        let snapshot = Snapshot {
            theme,
            parsed,
            fonts: Fonts {
                omarchy,
                ..Fonts::from_sources(shell, text(USER_SHELL), family)
            },
            buttons: Layout::from_settings(
                [GTK_SETTINGS, GTK3_SETTINGS]
                    .into_iter()
                    .filter_map(|at| input.optional.get(at).as_deref()),
            ),
        };
        (snapshot, failure)
    }
}

impl Sources {
    pub(super) fn report_fontconfig_overflow(&self, overflow: bool) {
        let previous = self
            .fontconfig_overflow
            .swap(overflow, std::sync::atomic::Ordering::Relaxed);
        if overflow && !previous {
            self.diagnostics.presentation(
                "fontconfig",
                format_args!("drop-in scan reached the {FONTCONFIG_DROPIN_CAP}-entry limit; bypassing the font cache"),
            );
        }
    }
}

#[path = "source_files.rs"]
mod files;

#[cfg(test)]
#[path = "source_desktop_tests.rs"]
mod desktop_tests;

#[cfg(test)]
#[path = "source_fontconfig_tests.rs"]
mod fontconfig_tests;

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../window/glass_test_bridge.rs"]
mod glass_test_bridge;
