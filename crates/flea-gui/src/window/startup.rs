//! Startup policy shared by window creation and later tab adapters.
use flea::jsondoc::Json;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const LISTING_WAIT_MS: u64 = 10_000;
pub const INSPECT_WAIT_MS: u64 = 10_000;
// user-dirs.dirs is about a dozen lines, so a larger file is not one xdg-user-dirs wrote.
const MAX_USER_DIRS_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    pub path: Option<String>,
    pub select: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgumentError {
    pub key: &'static str,
    pub argument: String,
}

impl Arguments {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, ArgumentError> {
        let error = |key, argument| ArgumentError { key, argument };
        let mut out = Self::default();
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--select" => {
                    out.select = Some(
                        args.next()
                            .ok_or_else(|| error("window.select_required", String::new()))?,
                    )
                }
                "--" => {
                    if let Some(path) = args.next()
                        && (out.path.replace(path).is_some() || args.next().is_some())
                    {
                        return Err(error("window.one_directory", String::new()));
                    }
                    break;
                }
                flag if flag.starts_with('-') => {
                    return Err(error("window.unknown_flag", argument))
                }
                _ if out.path.is_none() => out.path = Some(argument),
                _ => return Err(error("window.one_directory", String::new())),
            }
        }
        Ok(out)
    }

    pub fn absolutize(&mut self, cwd: &Path) {
        for value in [&mut self.path, &mut self.select].into_iter().flatten() {
            #[cfg(windows)]
            {
                let slash = value.replace('\\', "/");
                if slash.len() >= 2 && slash.as_bytes()[1] == b':' {
                    *value = format!("/{slash}");
                    continue;
                }
            }
            if !value.is_empty() && !value.starts_with('/') && !value.contains("://") {
                let joined = flea::bytename::path_text(&cwd.join(flea::bytename::view(&*value)))
                    .into_owned();
                #[cfg(windows)]
                {
                    let slash = joined.replace('\\', "/");
                    *value = if slash.len() >= 2 && slash.as_bytes()[1] == b':' {
                        format!("/{slash}")
                    } else {
                        slash
                    };
                }
                #[cfg(not(windows))]
                {
                    *value = joined;
                }
            }
        }
        if self.path.is_none() {
            self.path = self
                .select
                .as_deref()
                .and_then(|path| Path::new(path).parent())
                .map(|path| path.to_string_lossy().into_owned());
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    List,
    Columns,
    Grid,
    Dual,
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub data: Json,
    render: super::render_settings::RenderSettings,
    pub(crate) initial: Option<super::settings::initial::Initial>,
    pub view: View,
    pub rail_width: f32,
    pub columns: usize,
    pub split: f32,
    pub newest: Vec<String>,
    /// The sidebar toggle docks the Auto-hide rail for this window, without writing `places`.
    pub rail_pinned: bool,
}

fn word<'a>(value: &'a Json, key: &str) -> &'a str {
    value.get(key).and_then(Json::as_str).unwrap_or("")
}

impl Settings {
    /// A temporary overlay leaves the stored width and Show sidebar setting intact.
    pub(crate) fn rail_mode(&self, width: f32, view: View, min: f32) -> crate::rail::Mode {
        use crate::rail::Mode;
        let mode = self.rail_placement();
        if mode == Mode::Docked && !self.rail_dock_fits(width, view, min) {
            Mode::Overlay
        } else {
            mode
        }
    }

    pub(crate) fn rail_dock_fits(&self, width: f32, view: View, min: f32) -> bool {
        let panes = if view == View::Dual {
            2. * min + 1.
        } else {
            min
        };
        width >= self.rail_width + panes
    }

    pub(crate) fn configured_rail(data: &Json) -> crate::rail::Mode {
        crate::rail::Mode::from_places(data.get("places").unwrap_or(&Json::Null))
    }

    pub fn from_json(data: Json) -> Self {
        let view = match word(&data, "view") {
            "list" => View::List,
            "grid" => View::Grid,
            "columns" => View::Columns,
            "dual" => View::Dual,
            _ => View::List,
        };
        let places = data.get("places").unwrap_or(&Json::Null);
        // A hidden rail keeps its width under Auto-hide, where the toolbar can pin it open.
        let rail_width = if Self::configured_rail(&data) == crate::rail::Mode::Hidden {
            0.
        } else {
            places
                .get("sidebarWidth")
                .and_then(Json::as_f64)
                .unwrap_or(192.) as f32
        };
        let columns = data
            .get("columnsLimit")
            .and_then(Json::as_f64)
            .unwrap_or(3.) as usize;
        let split = data
            .get("dual")
            .and_then(|dual| dual.get("split"))
            .and_then(Json::as_f64)
            .unwrap_or(5000.) as f32
            / 10_000.;
        Self {
            render: super::render_settings::RenderSettings::read(&data),
            data,
            initial: None,
            view,
            rail_width,
            columns,
            split,
            newest: Vec::new(),
            rail_pinned: false,
        }
    }

    pub(crate) fn render(&self) -> super::render_settings::RenderSettings {
        // Unit fixtures edit the document in place; every production writer refreshes what it changed.
        if cfg!(test) {
            return super::render_settings::RenderSettings::read(&self.data);
        }
        debug_assert_eq!(
            self.render,
            super::render_settings::RenderSettings::read(&self.data),
            "a settings write left the frame's copy stale"
        );
        self.render
    }

    /// The copy a release frame draws from, which `render` replaces under test.
    #[cfg(test)]
    pub(super) fn cached_render(&self) -> super::render_settings::RenderSettings {
        self.render
    }

    pub(crate) fn refresh_render_widths(&mut self) {
        self.render.widths = crate::list::columns::StoredWidths::from_settings(&self.data);
    }

    /// The rail's placement from `places`, docked while the toolbar has pinned an Auto-hide rail.
    pub(crate) fn rail_placement(&self) -> crate::rail::Mode {
        match Self::configured_rail(&self.data) {
            crate::rail::Mode::Overlay if self.rail_pinned => crate::rail::Mode::Docked,
            mode => mode,
        }
    }

    pub fn start_path(&self, home: &str, named: Option<&str>) -> String {
        if let Some(path) = named.filter(|path| !path.is_empty()) {
            return path.into();
        }
        let path = match word(&self.data, "startIn") {
            "last" => word(&self.data, "lastPath"),
            "folder" => word(&self.data, "startFolder"),
            _ => "",
        };
        if path.is_empty() {
            home.into()
        } else {
            path.into()
        }
    }

    pub fn new_tab_path(&self, here: &str, home: &str) -> String {
        match word(&self.data, "newTab") {
            "home" => home.into(),
            "start" => self.start_path(home, None),
            _ => here.into(),
        }
    }

    pub fn dual_paths(&self, start: &str, named: Option<&str>) -> ([String; 2], Option<usize>) {
        let dual = self.data.get("dual").unwrap_or(&Json::Null);
        let saved = dual.get("paths").and_then(Json::as_array).unwrap_or(&[]);
        let named = named.filter(|path| !path.is_empty());
        if saved.len() != 2 {
            let only = named.unwrap_or(start).to_owned();
            return ([only.clone(), only], named.map(|_| 0));
        }
        let mut paths = [
            saved[0].as_str().unwrap_or(start).into(),
            saved[1].as_str().unwrap_or(start).into(),
        ];
        let side = usize::from(dual.get("focus").and_then(Json::as_f64) == Some(1.));
        if let Some(named) = named {
            paths[side] = named.into();
        }
        (paths, named.map(|_| side))
    }

    /// Settings > View "Open items with": Pane.qml reads its singleClick as this same word, so only "single" opens on one click.
    pub fn single_click_open(&self) -> bool {
        word(&self.data, "openMode") == "single"
    }
}

pub fn binary() -> PathBuf {
    binary_for(
        flea::install_paths::current_exe().as_deref(),
        std::env::var_os("FLEA_BIN").as_deref(),
    )
}

fn binary_for(exe: Option<&Path>, manual: Option<&OsStr>) -> PathBuf {
    let exe_name = if cfg!(windows) { "flea.exe" } else { "flea" };
    manual
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            let sibling = exe?.with_file_name(exe_name);
            sibling.is_file().then_some(sibling)
        })
        .unwrap_or_else(|| exe_name.into())
}

// Read through the existing schema owner; no alternate persistence or schema is introduced here.
pub fn load_settings() -> Result<Settings, String> {
    let store = flea::uistore::Store::user()?;
    let (data, initial) = super::settings::initial::Initial::read(&store);
    let home = std::env::var_os("HOME")
        .or_else(|| {
            #[cfg(windows)]
            {
                std::env::var_os("USERPROFILE")
            }
            #[cfg(not(windows))]
            {
                None
            }
        })
        .map(PathBuf::from)
        .unwrap_or_default();
    let mut settings = Settings::from_json(data);
    settings.initial = Some(initial);
    // Read once on the startup worker, never on a frame: the folders that open newest first.
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    // Before the window, so a fifo or an endless file in its place reads as no file rather than a launch that never opens.
    let body = flea::userfile::read_text(&config.join("user-dirs.dirs"), MAX_USER_DIRS_BYTES)
        .unwrap_or_default();
    settings.newest = crate::navigation::folder_state::newest_paths(&body, &home.to_string_lossy());
    Ok(settings)
}

#[derive(Clone, Debug)]
pub struct Launch {
    pub tabs: Option<crate::tabs::state::Plan>,
    pub settings: Settings,
    pub paths: [String; 2],
    pub select: [Option<String>; 2],
    pub focus: usize,
    pub unlock: Option<String>,
}

impl Launch {
    pub fn resolve(settings: Settings, args: Arguments, home: &str) -> Self {
        let tabs =
            crate::tabs::state::restore_plan(&settings.data, args.path.as_deref().unwrap_or(""));
        let start = tabs
            .as_ref()
            .and_then(|plan| plan.paths.get(plan.index))
            .cloned()
            .unwrap_or_else(|| settings.start_path(home, args.path.as_deref()));
        let (paths, launch_side) = settings.dual_paths(&start, args.path.as_deref());
        let focus = if settings.view == View::Dual {
            usize::from(
                settings
                    .data
                    .get("dual")
                    .and_then(|v| v.get("focus"))
                    .and_then(Json::as_f64)
                    == Some(1.),
            )
        } else {
            0
        };
        let paths = if settings.view == View::Dual {
            paths
        } else {
            [start, paths[1].clone()]
        };
        let mut select = [None, None];
        select[if settings.view == View::Dual {
            launch_side.unwrap_or(focus)
        } else {
            0
        }] = args.select;
        Self {
            tabs,
            settings,
            paths,
            select,
            focus,
            unlock: None,
        }
    }
}

pub fn new_window_command(path: &str) -> Command {
    let mut command = Command::new(binary());
    crate::tabs::transfer::fresh_launch(&mut command);
    command
        .args(flea::bytename::args(["--gui", "--", path]))
        .env("FLEA_FRONTEND", "gpui")
        .env_remove("FLEA_PATH")
        .env_remove("FLEA_SELECT");
    command
}

#[cfg(test)]
#[path = "startup_exact_tests.rs"]
mod startup_exact_tests;
#[cfg(test)]
mod startup_view_tests {
    use super::*;

    #[test]
    fn binary_override_then_bundled_sibling_then_path_lookup() -> std::io::Result<()> {
        let root = crate::g2::media_preview::TestRoot::new();
        let exe = root.0.join("flea-gui");
        let sibling = root.0.join("flea");
        std::fs::write(&exe, "")?;
        std::fs::write(&sibling, "")?;

        let resolve = |value| binary_for(Some(&exe), value);
        let manual = OsStr::new("/fixture/flea");
        assert_eq!(resolve(Some(manual)), Path::new(manual));
        assert_eq!(resolve(Some(OsStr::new(""))), sibling);
        assert_eq!(resolve(None), sibling);
        std::fs::remove_file(&sibling)?;
        std::fs::create_dir(&sibling)?;
        assert_eq!(resolve(None), Path::new("flea"));
        Ok(())
    }

    #[test]
    fn fresh_state_opens_list_and_saved_words_survive() {
        assert_eq!(
            Settings::from_json(flea::uistate::from_file("{}")).view,
            View::List
        );
        for (word, want) in [
            ("list", View::List),
            ("grid", View::Grid),
            ("columns", View::Columns),
            ("dual", View::Dual),
        ] {
            let data = flea::jsondoc::parse(&format!(r#"{{"view":"{word}"}}"#)).unwrap();
            assert_eq!(Settings::from_json(data).view, want, "saved {word}");
        }
        assert_eq!(
            Settings::from_json(flea::jsondoc::parse(r#"{"view":"bogus"}"#).unwrap()).view,
            View::List
        );
        assert_eq!(
            Settings::from_json(flea::jsondoc::parse("{}").unwrap()).view,
            View::List
        );
    }
}
