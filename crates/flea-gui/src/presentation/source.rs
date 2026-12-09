use super::Fonts;
use crate::palette::{ParsedTheme, Theme};
use gpui::App;
use std::{
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone, PartialEq)]
pub struct Snapshot {
    pub theme: Theme,
    pub parsed: ParsedTheme,
    pub fonts: Fonts,
}

impl Snapshot {
    pub fn install(&self, cx: &mut App) {
        cx.set_global(self.theme);
        cx.set_global(self.parsed);
        cx.set_global(self.fonts.clone());
    }
}

/// How many files a presentation reads: seven Omarchy and fontconfig inputs, then three GTK 4 stylesheets and settings.ini.
pub(super) const INPUT_COUNT: usize = 11;
// The first of the three GTK 4 stylesheets in `Sources::inputs`.
const GTK_SHEETS: usize = 7;
const GTK_SETTINGS: usize = 10;
pub(super) type Inputs = [Option<String>; INPUT_COUNT];
/// The most bytes one input may hold; a larger file is refused, never cut.
pub(super) const INPUT_CAP: usize = 65536;
pub(super) type Stamps = [Option<(u64, u64, u64, i64, i64, i64, i64, u32)>; INPUT_COUNT];

/// The files a presentation reads, and where the resolved font family is cached.
pub(super) struct Sources {
    inputs: [PathBuf; INPUT_COUNT],
    cache: PathBuf,
    // The state folder keeps GTK inputs inactive even while Omarchy swaps themes.
    omarchy: Option<PathBuf>,
}

impl Sources {
    #[cfg(test)]
    pub fn at(inputs: [PathBuf; INPUT_COUNT], cache: PathBuf) -> Self {
        Self {
            inputs,
            cache,
            omarchy: None,
        }
    }

    #[cfg(test)]
    pub fn with_omarchy(mut self, dir: PathBuf) -> Self {
        self.omarchy = Some(dir);
        self
    }

    fn omarchy_dir(&self) -> bool {
        self.omarchy.as_deref().is_some_and(Path::is_dir)
    }

    /// GTK inputs are active only without an Omarchy install.
    fn active(at: usize, omarchy_dir: bool) -> bool {
        at < GTK_SHEETS || !omarchy_dir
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
        Self::from_dirs(home, config, state)
    }

    /// The inputs under these home, config and state folders, so a test needs no process environment.
    fn from_dirs(home: PathBuf, config: PathBuf, state: PathBuf) -> Self {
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
                // Without an Omarchy theme the palette comes from what GTK 4 apps are given:
                // gtk.css, the colors.css a KDE or theme export imports into it, and the
                // wallpaper palette DankMaterialShell writes beside them.
                config.join("gtk-4.0/gtk.css"),
                config.join("gtk-4.0/colors.css"),
                config.join("gtk-4.0/dank-colors.css"),
                config.join("gtk-4.0/settings.ini"),
            ],
            cache: state.join("flea/fc-match-monospace"),
            // The same HOME-based folder the theme is read from, whatever XDG_STATE_HOME says.
            omarchy: Some(home.join(".local/state/omarchy")),
        }
    }

    /// The folders that hold the inputs, and the one the theme folder is swapped into, for the waker to watch.
    pub fn dirs(&self) -> Vec<PathBuf> {
        let omarchy_dir = self.omarchy_dir();
        let mut dirs: Vec<PathBuf> = self
            .inputs
            .iter()
            .enumerate()
            .filter(|(at, _)| Self::active(*at, omarchy_dir))
            .filter_map(|(_, input)| input.parent())
            .map(Path::to_path_buf)
            .collect();
        dirs.extend(
            self.inputs[0]
                .parent()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        );
        dirs.sort();
        dirs.dedup();
        dirs
    }

    fn read_one(path: &Path) -> io::Result<Option<String>> {
        let mut text = String::new();
        let file = match flea::backend::regfile::open_if_regular(path, 0) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        file.take(INPUT_CAP as u64 + 1).read_to_string(&mut text)?;
        if text.len() > INPUT_CAP {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some(text))
    }

    /// Every input or the first failure: a live change that cannot be read keeps the last complete snapshot.
    /// On an Omarchy install GTK inputs cannot hold back an Omarchy change.
    pub fn read(&self) -> io::Result<Inputs> {
        let mut inputs: Inputs = std::array::from_fn(|_| None);
        let omarchy_dir = self.omarchy_dir();
        for at in (0..INPUT_COUNT).filter(|&at| Self::active(at, omarchy_dir)) {
            inputs[at] = Self::read_one(&self.inputs[at])?;
        }
        Ok(inputs)
    }

    /// The launch read: an input that cannot be read counts as absent and is reported, never refused.
    pub fn read_for_launch(&self) -> (Inputs, Vec<String>) {
        let mut inputs = std::array::from_fn(|_| None);
        let mut failures = Vec::new();
        let omarchy_dir = self.omarchy_dir();
        for (at, (path, input)) in self.inputs.iter().zip(&mut inputs).enumerate() {
            if !Self::active(at, omarchy_dir) {
                continue;
            }
            match Self::read_one(path) {
                Ok(text) => *input = text,
                Err(error) => failures.push(format!("{}: {error}", path.display())),
            }
        }
        (inputs, failures)
    }

    /// What identifies each input without reading it, so an unchanged input costs one stat and no probe.
    pub fn stamps(&self) -> Stamps {
        let omarchy_dir = self.omarchy_dir();
        std::array::from_fn(|at| {
            if !Self::active(at, omarchy_dir) {
                return None;
            }
            let meta = std::fs::metadata(&self.inputs[at]).ok()?;
            Some((
                meta.dev(),
                meta.ino(),
                meta.size(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.ctime(),
                meta.ctime_nsec(),
                meta.mode(),
            ))
        })
    }

    /// The snapshot for these inputs. A probe that fails keeps `fallback` for the family and is returned for the log.
    pub fn resolve(&self, input: &Inputs, fallback: &str) -> (Snapshot, Option<io::Error>) {
        self.resolve_with(input, fallback, super::face::fc_match, super::face::LAUNCH)
    }

    /// The retry's resolve after a quick probe timed out: the same inputs, with time for a cold fontconfig cache to answer.
    pub fn resolve_patient(&self, input: &Inputs, fallback: &str) -> (Snapshot, Option<io::Error>) {
        self.resolve_with(input, fallback, super::face::fc_match, super::face::PATIENT)
    }

    fn resolve_with(
        &self,
        input: &Inputs,
        fallback: &str,
        probe: impl FnOnce() -> std::process::Command,
        deadline: std::time::Duration,
    ) -> (Snapshot, Option<io::Error>) {
        let text = |at: usize| input[at].as_deref().unwrap_or("");
        // An Omarchy theme names the palette; elsewhere the GTK sheets do, the imported colors.css
        // first, gtk.css over it, and the DankMaterialShell palette last.
        let desktop;
        let colours = match input[0].as_deref() {
            Some(omarchy) => omarchy,
            None => {
                desktop = flea::desktop_palette::colours_text(&[text(8), text(7), text(9)]);
                &desktop
            }
        };
        let (mut theme, parsed) = Theme::from_text_observed(colours);
        theme.glass = crate::window::glass::Inputs::resolve(
            text(0),
            text(1),
            text(2),
            input[5].is_some(),
            input[6].is_some(),
        );
        let (family, failure) =
            match super::face_cache::family_within(&input[3..5], &self.cache, probe, deadline) {
                Ok(family) => (family, None),
                Err(error) => (fallback.to_owned(), Some(error)),
            };
        let desktop_font;
        let shell = if input[1].is_none() && input[2].is_none() {
            desktop_font = flea::desktop_font::shell_text(text(GTK_SETTINGS));
            &desktop_font
        } else {
            text(1)
        };
        let snapshot = Snapshot {
            theme,
            parsed,
            fonts: Fonts::from_sources(shell, text(2), family),
        };
        (snapshot, failure)
    }
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../window/glass_test_bridge.rs"]
mod glass_test_bridge;
