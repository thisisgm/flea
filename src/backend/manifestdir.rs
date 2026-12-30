// The private folder a tree-copy manifest lives in: another filesystem first, never inside the copy.
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Component, Path, PathBuf};

unsafe extern "C" {
    fn getuid() -> u32;
}

// Owner-only manifest directory, so a planted symlink cannot redirect the anonymous file.
const MANIFEST_MODE: u32 = 0o700;

pub fn current_uid() -> u32 {
    unsafe { getuid() }
}

// Sample input: XDG_RUNTIME_DIR=/run/user/1000 gives /run/user/1000/flea.
pub fn candidate_dirs(uid: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(runtime) = crate::userfile::env_dir("XDG_RUNTIME_DIR") {
        out.push(runtime.join("flea"));
    }
    out.push(PathBuf::from(format!("/run/user/{uid}/flea")));
    out.push(PathBuf::from(format!("/dev/shm/flea-{uid}")));
    out.push(std::env::temp_dir().join("flea"));
    out
}

// Where a copy's records can go, in order: the runtime folders, then the history's own folder and the state folder.
pub(crate) fn record_dirs(uid: u32) -> Vec<PathBuf> {
    let mut out = candidate_dirs(uid);
    out.extend(crate::userfile::env_dir("FLEA_UNDO_DIR"));
    out.extend(crate::userfile::state_home().ok().map(|state| state.join("flea/copy-manifests")));
    out
}

// The folders that may hold the records of one copy. One on neither drive goes first, because it keeps no drive busy; a
// machine with one or two drives keeps them beside the copy. None is ever inside the source or the copy itself.
pub(crate) fn stores<'a>(candidates: &'a [PathBuf], src: &Path, dst: &Path, uid: u32) -> impl Iterator<Item = PathBuf> + 'a {
    let (src, dst, forbid) = (resolved(src), resolved(dst), forbid_for(src, dst));
    let outside: Vec<&PathBuf> = candidates
        .iter()
        // Past a folder that does not exist yet, a ".." hides where the path ends, which could be inside the source.
        .filter(|dir| dir.is_absolute() && !dir.components().any(|part| part == Component::ParentDir))
        .filter(|dir| {
            let dir = resolved(dir);
            !dir.starts_with(&src) && !dir.starts_with(&dst)
        })
        .collect();
    let beside = outside.clone();
    let apart = outside.into_iter().filter(move |dir| existing_dev(dir).is_some_and(|dev| !forbid.contains(&dev)));
    apart.chain(beside).filter(move |dir| ensure_owned(dir, uid)).cloned()
}

// The path with every link in the part of it that exists followed.
fn resolved(path: &Path) -> PathBuf {
    let real = |known: &Path| {
        let rest = path.strip_prefix(known).ok()?;
        Some(known.canonicalize().ok()?.join(rest))
    };
    path.ancestors().find_map(real).unwrap_or_else(|| path.to_path_buf())
}

// Nearest existing ancestor's device, so a destination that does not exist yet still forbids its filesystem.
pub fn existing_dev(path: &Path) -> Option<u64> {
    let mut cur: Option<&Path> = Some(path);
    while let Some(p) = cur {
        if let Ok(meta) = p.symlink_metadata() {
            return Some(meta.dev());
        }
        cur = p.parent();
    }
    None
}

// An existing directory this uid owns at mode 0700 is reused; anything else is skipped, never repaired.
fn ensure_owned(dir: &Path, uid: u32) -> bool {
    use std::os::unix::fs::PermissionsExt;
    match dir.symlink_metadata() {
        Ok(meta) => {
            meta.is_dir()
                && !meta.file_type().is_symlink()
                && meta.uid() == uid
                && meta.permissions().mode() & 0o777 == MANIFEST_MODE
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Created owner-only, then re-read rather than trusted, so a planted symlink loses.
            std::fs::DirBuilder::new().recursive(true).mode(MANIFEST_MODE).create(dir).is_ok()
                && matches!(dir.symlink_metadata(), Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() && meta.uid() == uid)
        }
        Err(_) => false,
    }
}

// First candidate on neither forbidden device wins; every other is skipped, and none qualifying is an error.
#[cfg(test)]
pub fn pick(candidates: &[PathBuf], forbid: &[u64], uid: u32) -> Result<PathBuf, String> {
    qualifying_dirs(candidates, forbid, uid)
        .into_iter()
        .next()
        .ok_or_else(|| "no runtime directory for the copy manifest stays off the copy filesystems".into())
}

// Every candidate that qualifies, in order, so a caller can try each one until it holds an anonymous file.
pub fn qualifying_dirs(candidates: &[PathBuf], forbid: &[u64], uid: u32) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in candidates {
        if !ensure_owned(dir, uid) {
            continue;
        }
        match dir.symlink_metadata() {
            Ok(meta) if !forbid.contains(&meta.dev()) => out.push(dir.clone()),
            _ => {}
        }
    }
    out
}

// The devices one copy must stay off, source and destination, the destination read through its nearest existing parent because it rarely exists yet.
pub fn forbid_for(src: &Path, dst: &Path) -> Vec<u64> {
    let mut forbid = Vec::new();
    if let Some(dev) = existing_dev(src) {
        forbid.push(dev);
    }
    if let Some(dev) = existing_dev(dst)
        && !forbid.contains(&dev) {
            forbid.push(dev);
        }
    forbid
}

#[cfg(test)]
#[path = "manifestdir_tests.rs"]
mod tests;
