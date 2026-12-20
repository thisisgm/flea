use super::read_manifest;
use flea::ui_logic_plugin_settings::manifest::{self, Invalid, Manifest};
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(super) fn bundled_dir() -> Option<PathBuf> {
    resolve_bundled_dir(
        std::env::var_os("FLEA_BUNDLED_PLUGINS_DIR"),
        || flea::install_paths::install_share_dir(""),
        Path::new("/usr/share/flea/plugins"),
    )
}

fn resolve_bundled_dir(
    override_dir: Option<OsString>,
    prefix_share: impl FnOnce() -> Option<PathBuf>,
    system: &Path,
) -> Option<PathBuf> {
    if let Some(dir) = override_dir.filter(|dir| !dir.is_empty()) {
        return Some(dir.into());
    }
    if let Some(share) = prefix_share() {
        let modern = share.join("plugins");
        if real_dir(&modern) {
            return Some(modern);
        }
        // Standalone v0.5.2 moved the tarball's examples under share/flea.
        let examples = share.join("examples");
        let legacy = examples.join("plugins");
        if real_dir(&examples) && real_dir(&legacy) {
            return Some(legacy);
        }
    }
    real_dir(system).then(|| system.to_path_buf())
}

fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

pub(super) struct Discovered {
    pub folder: PathBuf,
    pub identity: String,
    pub revision: String,
    pub manifest: Result<Manifest, Invalid>,
}

// The installed folders, each with its manifest or the reason it has none.
pub(super) fn discovered(dir: &Path, bundled: bool) -> Vec<Discovered> {
    let mut found: Vec<_> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok().map(|n| (n, e.path())))
                .filter_map(|(name, path)| {
                    if name.starts_with('.') {
                        return None;
                    }
                    let meta = if bundled { path.symlink_metadata() } else { path.metadata() }.ok()?;
                    meta.is_dir().then_some((name, path, meta))
                })
                .take(256)
                .collect()
        })
        .unwrap_or_default();
    found.sort_by_key(|(name, ..)| name.to_lowercase());
    found
        .into_iter()
        .map(|(name, path, meta)| {
            let identity = format!(
                "{bundled}:{}:{}:{:?}:{}",
                meta.dev(),
                meta.ino(),
                meta.created().ok(),
                flea::bytename::path_text(&path)
            );
            let stamp = stamp(&path.join("manifest.json"));
            let manifest = match read_manifest(&path) {
                Some(text) => manifest::parse(&text, false),
                None => Err(Invalid::new("manifest", name)),
            };
            let revision = manifest.as_ref().map_or_else(|_| String::new(), |m| {
                revision(&path, &m.run, &stamp)
            });
            Discovered { folder: path, identity, revision, manifest }
        })
        .collect()
}

// The same precedence as discovery, without looking up worker state.
pub(super) fn active(env: &super::Env, id: &str) -> Option<Discovered> {
    let user = discovered(&env.dir, false);
    for copy in user {
        if copy.manifest.as_ref().is_ok_and(|manifest| manifest.id == id) {
            return Some(copy);
        }
        if copy.manifest.is_err() && copy.folder.file_name().is_some_and(|name| name == id) {
            return None;
        }
    }
    discovered(env.bundled_dir.as_deref()?, true)
        .into_iter()
        .find(|copy| copy.manifest.as_ref().is_ok_and(|manifest| manifest.id == id))
}

fn stamp(path: &Path) -> String {
    fs::metadata(path).map_or_else(
        |_| String::new(),
        |m| format!("{}:{}:{}:{}:{}:{}:{}",
            m.dev(), m.ino(), m.size(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()),
    )
}

fn revision(folder: &Path, run: &str, manifest_stamp: &str) -> String {
    let git = folder.join(".git");
    let head = git.join("HEAD");
    let mut revision = format!("{manifest_stamp}/{}", stamp(&folder.join(run)));
    if real_dir(&git) {
        use std::fmt::Write;
        let _ = write!(revision, "/{}", stamp(&head));
        let reference = crate::backend::regfile::open_if_regular(&head, crate::oflags::O_NOFOLLOW)
            .ok()
            .and_then(|file| crate::backend::pluginfs::read_bounded(file, 4096));
        if let Some(reference) = reference.as_deref().and_then(|line| line.trim().strip_prefix("ref: "))
            && reference.starts_with("refs/")
            && manifest::is_inner_path(reference)
        {
            let _ = write!(revision, "/{}/{}", stamp(&git.join(reference)), stamp(&git.join("packed-refs")));
        }
    }
    revision
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::plugins::installed;
    use crate::backend::plugins_tests::env;
    use crate::backend::testdir::TestDir;
    use flea::ui_logic_plugin_settings::wire::Source;
    use std::collections::HashSet;
    use std::process::Command;

    #[test]
    fn bundled_path_prefers_override_then_executable_prefix_then_system() {
        let dir = TestDir::new("bundled-prefix");
        let system = dir.dir("system/share/flea/plugins");
        let prefix = dir.dir("prefix/share/flea/plugins");
        dir.dir("prefix/bin");
        let exe = dir.file("prefix/bin/flea", "");
        let beside_exe = || flea::install_paths::install_share_dir_from(&exe, "");
        let override_dir = dir.join("explicit-missing");
        assert_eq!(
            resolve_bundled_dir(Some(override_dir.clone().into_os_string()), beside_exe, &system),
            Some(override_dir)
        );
        assert_eq!(
            resolve_bundled_dir(Some("".into()), beside_exe, &system),
            Some(prefix)
        );
        assert_eq!(resolve_bundled_dir(None, || None, &system), Some(system));
        assert_eq!(resolve_bundled_dir(None, || None, &dir.join("missing")), None);
    }

    #[test]
    fn standalone_052_layout_discovers_the_full_bundle() {
        let dir = TestDir::new("bundled-legacy-prefix");
        dir.dir("prefix/bin");
        let exe = dir.file("prefix/bin/flea", "");
        let legacy = dir.join("prefix/share/flea/examples/plugins");
        let system = dir.join("missing-system");
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(Command::new("sh")
            .arg(repo.join("packaging/install-bundled-plugins.sh"))
            .arg(repo.join("examples/plugins"))
            .arg(&legacy)
            .status()
            .unwrap()
            .success());
        let resolve = || {
            resolve_bundled_dir(
                None,
                || flea::install_paths::install_share_dir_from(&exe, ""),
                &system,
            )
        };
        let mut env = env(&dir);
        env.bundled_dir = resolve();
        assert_eq!(env.bundled_dir.as_ref(), Some(&legacy));
        let plugins = installed(&env);
        let ids: HashSet<_> = plugins.iter().map(|p| &p.plugin.manifest.id).collect();
        assert_eq!(plugins.len(), 16);
        assert_eq!(ids.len(), 16);
        assert_eq!(plugins.iter().filter(|p| p.plugin.source == Source::Bundled).count(), 10);

        let modern = dir.join("prefix/share/flea/plugins");
        std::os::unix::fs::symlink(&legacy, &modern).unwrap();
        assert_eq!(resolve().as_ref(), Some(&legacy));
        fs::remove_file(&modern).unwrap();
        fs::create_dir(&modern).unwrap();
        assert_eq!(resolve(), Some(modern));
    }
}
