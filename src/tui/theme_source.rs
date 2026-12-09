use super::parse;
use flea::desktop_theme::{self, Desktop, PortalAppearance};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

pub(super) const THEME_BYTES: usize = 64 * 1024;
const THEME_POLL: Duration = Duration::from_millis(500);
const THEME_SETTLE: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct PaletteSource {
    pub(super) text: String,
    pub(super) explicit_ground: bool,
}

impl PaletteSource {
    fn terminal(text: String) -> Self {
        Self {
            text,
            explicit_ground: false,
        }
    }
}

pub(super) struct DesktopPaths {
    pub(super) config: PathBuf,
    state: PathBuf,
    kde_first: bool,
}

impl DesktopPaths {
    pub(super) fn current() -> Option<Self> {
        let config = crate::userfile::config_home().ok()?;
        let state = crate::userfile::env_dir("XDG_STATE_HOME")
            .or_else(|| {
                crate::userfile::home()
                    .ok()
                    .map(|home| home.join(".local/state"))
            })
            .unwrap_or_default();
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Some(Self {
            config,
            state,
            kde_first: desktop_theme::is_kde(&desktop),
        })
    }

    #[cfg(test)]
    pub(super) fn at(config: PathBuf, state: PathBuf, kde_first: bool) -> Self {
        Self {
            config,
            state,
            kde_first,
        }
    }

    fn palette(&self) -> String {
        let read = |name: &str| read_file(&self.config.join(name)).unwrap_or_default();
        let gtk4 = [
            "gtk-4.0/colors.css",
            "gtk-4.0/dank-colors.css",
            "gtk-4.0/gtk.css",
        ]
        .map(read);
        let gtk3 = ["gtk-3.0/colors.css", "gtk-3.0/gtk.css"].map(read);
        let settings = ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"].map(read);
        let desktop = Desktop {
            user: &read("flea/colors.toml"),
            kde: &read("kdeglobals"),
            gtk4: gtk4.each_ref().map(String::as_str),
            gtk3: gtk3.each_ref().map(String::as_str),
            settings: settings.each_ref().map(String::as_str),
            kde_first: self.kde_first,
        };
        let portal = (!self.state.as_os_str().is_empty())
            .then(|| read_file(&self.state.join(desktop_theme::PORTAL_CACHE)))
            .flatten()
            .and_then(|text| PortalAppearance::from_cache(&text));
        desktop_theme::resolve(None, false, &desktop, portal).text
    }
}

pub(super) fn path() -> PathBuf {
    crate::userfile::home()
        .map(|home| home.join(".local/state/omarchy/current/theme/colors.toml"))
        .unwrap_or_default()
}

pub(super) fn desktop_for(path: &Path) -> Option<DesktopPaths> {
    (path == self::path()).then(DesktopPaths::current).flatten()
}

#[cfg(test)]
pub(super) fn read(path: &Path) -> Option<String> {
    read_at(path, desktop_for(path).as_ref())
}

#[cfg(test)]
pub(super) fn read_at(path: &Path, desktop: Option<&DesktopPaths>) -> Option<String> {
    read_palette(path, desktop).map(|palette| palette.text)
}

fn read_palette(path: &Path, desktop: Option<&DesktopPaths>) -> Option<PaletteSource> {
    let Some(desktop) = desktop else {
        return read_file(path).map(PaletteSource::terminal);
    };
    // Omarchy's state directory keeps desktop reads out during a theme swap as well.
    if path.ancestors().nth(3).is_some_and(Path::is_dir) {
        return read_file(path)
            .filter(|text| !parse(text).is_empty())
            .map(PaletteSource::terminal);
    }
    let text = desktop.palette();
    Some(PaletteSource {
        explicit_ground: !text.is_empty(),
        text,
    })
}

fn read_file(path: &Path) -> Option<String> {
    let file = crate::backend::regfile::open_if_regular(path, 0).ok()?;
    let mut bytes = Vec::new();
    file.take((THEME_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > THEME_BYTES {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
pub(super) fn settled(path: &Path, previous: Option<&str>, pause: impl FnOnce()) -> Option<String> {
    let previous = previous.map(|text| PaletteSource::terminal(text.to_owned()));
    settled_at(path, None, previous.as_ref(), pause).map(|palette| palette.text)
}

// Two matching reads guard against catching an in-place rewrite mid-save.
pub(super) fn settled_at(
    path: &Path,
    desktop: Option<&DesktopPaths>,
    previous: Option<&PaletteSource>,
    pause: impl FnOnce(),
) -> Option<PaletteSource> {
    let first = read_palette(path, desktop)?;
    if previous == Some(&first) || (desktop.is_none() && parse(&first.text).is_empty()) {
        return None;
    }
    pause();
    (read_palette(path, desktop)? == first).then_some(first)
}

/// A single worker follows theme switches without file reads in the event loop.
pub struct Watch {
    pub(in crate::tui) updates: mpsc::Receiver<PaletteSource>,
    stop: mpsc::Sender<()>,
}

impl Watch {
    pub fn start(path: PathBuf) -> Self {
        let desktop = desktop_for(&path);
        Self::start_at(path, desktop)
    }

    pub(super) fn start_at(path: PathBuf, desktop: Option<DesktopPaths>) -> Self {
        let (tx, updates) = mpsc::sync_channel(1);
        let (stop, wait) = mpsc::channel();
        std::thread::spawn(move || {
            let mut previous = None;
            loop {
                let mut stopped = false;
                let next = settled_at(&path, desktop.as_ref(), previous.as_ref(), || {
                    stopped = wait.recv_timeout(THEME_SETTLE).is_ok();
                });
                if let Some(palette) = next {
                    if tx.try_send(palette.clone()).is_ok() {
                        previous = Some(palette);
                    }
                }
                if stopped || wait.recv_timeout(THEME_POLL).is_ok() {
                    break;
                }
            }
        });
        Self { updates, stop }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    #[test]
    fn watch_follows_override_kde_gtk3_and_portal_cache() {
        let fixture = TestDir::new("cross-distro-tui");
        let config = fixture.dir("config");
        let state = fixture.dir("state");
        fixture.dir("config/flea");
        fixture.dir("config/gtk-3.0");
        fixture.dir("state/flea");
        let theme = fixture.join("home/.local/state/omarchy/current/theme/colors.toml");
        let override_file = fixture.file("config/flea/colors.toml", "background='#abcdef'\n");
        let kde = fixture.file(
            "config/kdeglobals",
            "[Colors:View]\nBackgroundNormal=34,51,68\nForegroundNormal=255,255,255\n",
        );
        let gtk3 = fixture.file(
            "config/gtk-3.0/gtk.css",
            "@define-color theme_bg_color #ddeeff; @define-color theme_fg_color #112233;",
        );
        fixture.file(
            "state/flea/portal-appearance",
            &PortalAppearance {
                scheme: 2,
                contrast: 1,
                accent: None,
            }
            .cache_text(),
        );
        let watcher = Watch::start_at(theme, Some(DesktopPaths::at(config, state, true)));
        let ground = || {
            let palette = watcher
                .updates
                .recv_timeout(Duration::from_secs(3))
                .unwrap();
            super::super::Theme::from_source(&palette, super::super::Depth::Truecolor).ground
        };
        assert_eq!(ground(), "#abcdef");
        fixture.replace_file(&override_file, "");
        assert_eq!(ground(), "#223344");
        fixture.replace_file(&kde, "");
        assert_eq!(ground(), "#ddeeff");
        fixture.replace_file(&gtk3, "");
        assert_eq!(ground(), "#ffffff");
    }
}
