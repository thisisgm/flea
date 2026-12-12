use std::ffi::OsStr;
use std::path::{Path, PathBuf};

const PROGRAM_ROOTS: &[&str] = &["/usr", "/nix/store", "/run/current-system"];

fn first(
    path: &OsStr,
    names: &[&str],
    check: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<PathBuf> {
    names
        .iter()
        .find_map(|name| candidates(path, name).find_map(&check))
}

pub(crate) const BAT_NAMES: &[&str] = &["bat", "batcat"];
const SEVEN_ZIP_NAMES: &[&str] = &["7z", "7zz"];

pub(crate) fn bat(path: &OsStr) -> Option<PathBuf> {
    first(path, BAT_NAMES, visible)
}

pub(crate) fn candidates<'a>(path: &'a OsStr, name: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(move |dir| dir.join(name))
}

pub(crate) fn visible(path: PathBuf) -> Option<PathBuf> {
    visible_under(path, PROGRAM_ROOTS.iter().map(Path::new))
}

fn visible_under<'a>(path: PathBuf, roots: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
    if !super::super::jail::executable_file(&path) {
        return None;
    }
    let target = path.canonicalize().ok()?;
    let mut original_visible = false;
    let mut target_visible = false;
    for root in roots {
        original_visible |= path.starts_with(root);
        target_visible |= target.starts_with(root);
    }
    if target_visible {
        // Keep a mounted alias such as qml pointing at qtchooser so it sees the expected argv[0].
        Some(if original_visible { path } else { target })
    } else {
        None
    }
}

pub(crate) fn seven_zip() -> Option<PathBuf> {
    seven_zip_for(&std::env::var_os("PATH").unwrap_or_default(), visible)
}

pub(crate) fn seven_zip_for(
    path: &OsStr,
    check: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<PathBuf> {
    first(path, SEVEN_ZIP_NAMES, check)
}

#[cfg(test)]
pub(crate) fn profile_only_mounts(programs: &[(&str, &Path)]) -> Vec<String> {
    use flea::bytename::ExactText as _;

    let mut mounts = ["--tmpfs", "/usr/bin", "--setenv", "PATH", "/usr/bin"]
        .map(String::from)
        .to_vec();
    for (name, source) in programs {
        mounts.extend([
            "--ro-bind".into(),
            source.exact_text().into_owned(),
            format!("/run/current-system/sw/bin/{name}"),
        ]);
    }
    mounts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::symlink;

    #[test]
    fn aliases_prefer_primary_names_and_skip_non_executables() {
        let root = TestDir::new("program-aliases");
        let search = root.path().as_os_str();
        for (names, alias) in [(BAT_NAMES, "batcat"), (SEVEN_ZIP_NAMES, "7zz")] {
            let resolve = || first(search, names, |path| visible_under(path, [root.path()]));
            assert_eq!(resolve(), None);
            let alternate = root.script(alias, "#!/bin/sh\nexit 0\n");
            assert_eq!(resolve(), Some(alternate.clone()));
            let primary = root.file(names[0], "");
            assert_eq!(resolve(), Some(alternate));
            root.script(names[0], "#!/bin/sh\nexit 0\n");
            assert_eq!(resolve(), Some(primary));
        }
    }

    #[test]
    fn mounted_programs_keep_aliases_and_canonicalize_nix_profiles() {
        let root = TestDir::new("mounted-programs");
        let store = root.join("nix/store");
        std::fs::create_dir_all(&store).unwrap();
        let exe = root.script("tool", "#!/bin/sh\nexit 0\n");
        let stored = store.join("tool");
        std::fs::rename(exe, &stored).unwrap();
        let profile = root.join("profile");
        symlink(&stored, &profile).unwrap();
        assert_eq!(visible_under(profile, [&*store]), Some(stored.clone()));
        let alias = store.join("alias");
        symlink(&stored, &alias).unwrap();
        assert_eq!(visible_under(alias.clone(), [&*store]), Some(alias));
        let external = root.script("external", "#!/bin/sh\nexit 0\n");
        let escaped = store.join("escaped");
        symlink(external, &escaped).unwrap();
        assert_eq!(visible_under(escaped, [&*store]), None);
    }
}
