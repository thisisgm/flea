//! User icon settings and bounded filesystem operations for visible rows.
#[cfg(target_os = "linux")]
mod directory;
#[cfg(windows)]
#[path = "platform/windows/custom_icons_directory.rs"]
mod directory;
#[cfg(not(any(target_os = "linux", windows)))]
#[path = "platform/portable/custom_icons_directory.rs"]
mod directory;
#[cfg(target_os = "linux")]
mod directory_fd;
mod overrides;
mod pack_directory;
mod pack_glob;
mod packs;
mod probe;

pub use directory::{can_edit_directory, folder_icon, probe_folder_icon};
pub use overrides::{load_overrides, save, Overrides};
pub use pack_directory::{discover, open_packs};
pub use packs::Pack;
#[doc(hidden)]
pub use probe::LocalMounts;

use std::path::{Component, Path, PathBuf};

pub fn config() -> Result<PathBuf, String> {
    crate::userfile::env_dir("XDG_CONFIG_HOME")
        .filter(|path| path.is_absolute())
        .map_or_else(
            || crate::userfile::home().map(|home| home.join(".config")),
            Ok,
        )
        .map(|base| base.join("flea"))
}

pub fn icon_name(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'+'))
}

fn image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["svg", "png", "webp"]
                .iter()
                .any(|kind| ext.eq_ignore_ascii_case(kind))
        })
}

pub fn valid_value(value: &str) -> bool {
    crate::ui_logic_plugin_settings::file_icons::valid_icon_value(value)
        && (icon_name(value) || (Path::new(value).is_absolute() && image(Path::new(value))))
}

fn confined_image(root: &Path, value: &Path) -> Option<PathBuf> {
    if !image(value)
        || !value
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let path = root.join(value).canonicalize().ok()?;
    (path.starts_with(root) && path.is_file()).then_some(path)
}

/// Opens the user image with a descriptor type check, including when its path changed after lookup.
pub fn open_image(path: &Path) -> Option<std::fs::File> {
    crate::backend::regfile::open_if_regular(path, 0)
        .ok()
        .map(|file| file.into_inner())
}

/// Opens the asset and confirms the file descriptor still belongs to this pack.
pub fn open_pack_asset(root: &Path, asset: &Path) -> Option<(std::fs::File, PathBuf)> {
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        let file = open_image(asset)?;
        let descriptor = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        if root.canonicalize().ok()?.as_path() != root
            || !descriptor.read_link().ok()?.starts_with(root)
        {
            return None;
        }
        Some((file, descriptor))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let canonical = asset.canonicalize().ok()?;
        let root_c = root.canonicalize().ok()?;
        if !canonical.starts_with(&root_c) {
            return None;
        }
        let file = open_image(&canonical)?;
        Some((file, canonical))
    }
}
