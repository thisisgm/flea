//! The Omarchy files one tag pass reads: the window mode toggles and the shell's transparency.
use super::run::warn_once;
use super::{glassy_opacity, uses_default, GlassyOpacity, Mode};
use std::fs;
use std::path::{Path, PathBuf};

/// Omarchy's toggle directory and the two shell.toml files, as the Glass reader finds them.
#[derive(Clone)]
pub(crate) struct Sources {
    toggles: PathBuf,
    user_shell: PathBuf,
    theme_shell: PathBuf,
}

impl Sources {
    pub(crate) fn from_env() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let state = std::env::var_os("XDG_STATE_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"));
        Self::under(&home, &state)
    }

    /// The same files under a given home and XDG state directory.
    pub(crate) fn under(home: &Path, state: &Path) -> Self {
        Self {
            toggles: state.join("omarchy/toggles/hypr"),
            user_shell: home.join(".config/omarchy/shell.toml"),
            theme_shell: home.join(".local/state/omarchy/current/theme/shell.toml"),
        }
    }

    /// The mode by the presence of the toggles alone, as `read` finds it.
    pub(super) fn mode(&self) -> Mode {
        let on = |name| self.toggles.join(name).is_file();
        Mode::from_toggles(on("window-glassy.lua"), on("window-opaque.lua"))
    }

    // Read on every pass so a mode switch or alpha edit is picked up.
    pub(super) fn read(&self) -> (Mode, bool, Option<GlassyOpacity>) {
        let glassy_path = self.toggles.join("window-glassy.lua");
        let glassy = fs::read_to_string(&glassy_path).ok();
        let mode = Mode::from_toggles(
            glassy.is_some() || glassy_path.is_file(),
            self.toggles.join("window-opaque.lua").is_file(),
        );
        let shell = |path: &Path| fs::read_to_string(path).unwrap_or_default();
        let uses = uses_default(&shell(&self.user_shell), &shell(&self.theme_shell));
        let opacity = glassy.as_deref().and_then(glassy_opacity);
        if mode == Mode::Glassy && opacity.is_none() {
            warn_once("Omarchy's Glassy toggle has no opacity rule Flea can follow");
        }
        (mode, uses, opacity)
    }
}
