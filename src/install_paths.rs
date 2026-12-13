//! Flea data and helpers installed next to the versioned bin directory.
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn system_helper_dirs() -> [&'static Path; 2] {
    [Path::new("/usr/lib/flea"), Path::new("/usr/libexec/flea")]
}

pub fn current_exe() -> Option<PathBuf> {
    std::env::current_exe().ok()?.canonicalize().ok()
}

pub fn install_share_dir(sub: &str) -> Option<PathBuf> {
    install_share_dir_from(&current_exe()?, sub)
}

pub fn install_lib_helper(name: &str) -> Option<PathBuf> {
    install_lib_helper_from(&current_exe()?, name)
}

pub fn helper_program_for(exe: Option<&Path>, manual: Option<&OsStr>, name: &str) -> PathBuf {
    helper_program_with(exe, manual, name, system_helper_dirs())
}

fn helper_program_with(
    exe: Option<&Path>,
    manual: Option<&OsStr>,
    name: &str,
    system: [&Path; 2],
) -> PathBuf {
    manual
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| install_lib_helper_from(exe?, name))
        .or_else(|| {
            system
                .iter()
                .map(|dir| dir.join(name))
                .find(|path| executable(path))
        })
        .unwrap_or_else(|| system[0].join(name))
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub fn install_share_dir_from(exe: &Path, sub: &str) -> Option<PathBuf> {
    let path = install_prefix_from(exe)?.join("share/flea").join(sub);
    path.is_dir().then_some(path)
}

pub fn install_lib_helper_from(exe: &Path, name: &str) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    let bin = exe.parent()?;
    let prefix = bin.parent()?;
    [
        prefix.join("lib/flea"),
        prefix.join("libexec/flea"),
        bin.join("tools"),
    ]
    .into_iter()
    .map(|directory| directory.join(name))
    .find(|path| executable(path))
}

fn install_prefix_from(exe: &Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    Some(exe.parent()?.parent()?.to_path_buf())
}

#[cfg(test)]
#[path = "install_paths_tests.rs"]
mod tests;
