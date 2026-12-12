//! Flea data and helpers installed next to the versioned bin directory.
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub fn current_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()?.canonicalize().ok()
}

pub fn install_share_dir(sub: &str) -> Option<PathBuf> {
    install_share_dir_from(&current_exe()?, sub)
}

pub fn install_lib_helper(name: &str) -> Option<PathBuf> {
    install_lib_helper_from(&current_exe()?, name)
}

pub fn helper_program_for(
    exe: Option<&Path>,
    manual: Option<&OsStr>,
    name: &str,
    fallback: &str,
) -> PathBuf {
    manual
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| install_lib_helper_from(exe?, name))
        .unwrap_or_else(|| fallback.into())
}

pub fn install_share_dir_from(exe: &Path, sub: &str) -> Option<PathBuf> {
    let path = install_prefix_from(exe)?.join("share/flea").join(sub);
    path.is_dir().then_some(path)
}

pub fn install_lib_helper_from(exe: &Path, name: &str) -> Option<PathBuf> {
    let path = install_prefix_from(exe)?.join("lib/flea").join(name);
    path.is_file().then_some(path)
}

fn install_prefix_from(exe: &Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    Some(exe.parent()?.parent()?.to_path_buf())
}

#[cfg(test)]
#[path = "install_paths_tests.rs"]
mod tests;
