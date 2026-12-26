use std::ffi::{OsStr, OsString};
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
const BSDTAR_NAMES: &[&str] = &["bsdtar"];
const SEVEN_ZIP_NAMES: &[&str] = &["7z", "7zz"];
const XZ_NAMES: &[&str] = &["xz"];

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

pub(crate) fn visible_under<'a>(path: PathBuf, roots: impl IntoIterator<Item = &'a Path>) -> Option<PathBuf> {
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

// Keep only PATH directories reachable through the jail's existing system mounts.
pub(crate) fn path_flags() -> [String; 3] {
    use flea::bytename::ExactText as _;

    let host = std::env::var_os("PATH").unwrap_or_else(|| OsString::from("/usr/bin:/bin"));
    let roots = PROGRAM_ROOTS.iter().copied().chain(["/bin"]).map(Path::new);
    let mounted = mounted_path(&host, &roots.collect::<Vec<_>>());
    let path = if mounted.is_empty() {
        OsString::from("/usr/bin:/bin")
    } else {
        mounted
    };
    ["--setenv".into(), "PATH".into(), Path::new(&path).exact_text().into_owned()]
}

// Sample input: "/usr/bin:/home/u/bin" with root "/usr" keeps "/usr/bin".
fn mounted_path(path: &OsStr, roots: &[&Path]) -> OsString {
    let inside = |path: &Path| roots.iter().any(|root| path.starts_with(root));
    let mut dirs = Vec::new();
    for dir in std::env::split_paths(path).filter(|dir| dir.is_absolute()) {
        if let Ok(target) = dir.canonicalize() {
            let candidate = if inside(&dir) && inside(&target) {
                dir
            } else if inside(&target) {
                target
            } else {
                continue;
            };
            if !dirs.contains(&candidate) {
                dirs.push(candidate);
            }
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

pub(crate) fn bsdtar() -> Option<PathBuf> {
    bsdtar_for(&std::env::var_os("PATH").unwrap_or_default(), visible)
}

pub(crate) fn bsdtar_for(
    path: &OsStr,
    check: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<PathBuf> {
    first(path, BSDTAR_NAMES, check)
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

pub(crate) fn xz() -> Option<PathBuf> {
    xz_for(&std::env::var_os("PATH").unwrap_or_default(), visible)
}

pub(crate) fn xz_for(
    path: &OsStr,
    check: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<PathBuf> {
    first(path, XZ_NAMES, check)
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
    #[test]
    fn jailed_path_keeps_system_bins_and_resolves_non_fhs_profiles() {
        let root = TestDir::new("jailed-path");
        let usr = root.dir("usr/bin");
        let store = root.dir("nix/store/pkg/bin");
        let profile = root.join("profile-bin");
        symlink(&store, &profile).unwrap();
        let outside = root.dir("home/bin");
        let host = std::env::join_paths([&outside, &profile, &usr, &store]).unwrap();
        assert_eq!(
            mounted_path(&host, &[&root.join("usr"), &root.join("nix/store")]),
            std::env::join_paths([&store, &usr]).unwrap(),
        );
    }

    #[test]
    fn bsdtar_for_resolves_a_nix_profile_and_rejects_unmounted_candidates() {
        let root = TestDir::new("bsdtar-nix");
        let store = root.join("nix/store");
        let pkg = store.join("abc-bsdtar/bin");
        std::fs::create_dir_all(&pkg).unwrap();
        let source = root.script("bsdtar-source", "#!/bin/sh\nexit 0\n");
        let stored = pkg.join("bsdtar");
        std::fs::rename(source, &stored).unwrap();
        let profile = root.dir("profile/bin");
        symlink(&stored, profile.join("bsdtar")).unwrap();
        let check = |path: PathBuf| visible_under(path, [&*store]);
        assert_eq!(bsdtar_for(profile.as_os_str(), check), Some(stored));
        let outside = root.script("outside-bsdtar", "#!/bin/sh\nexit 0\n");
        let search = root.dir("plain/bin");
        symlink(&outside, search.join("bsdtar")).unwrap();
        let unmounted = |path: PathBuf| visible_under(path, [&*store]);
        assert_eq!(bsdtar_for(search.as_os_str(), unmounted), None);
    }

}
