use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

extern "C" {
    fn geteuid() -> u32;
}

const MARKER: &str = ".flea-update-work";
const RESERVATION_ATTEMPTS: usize = 32;
static NEXT: AtomicUsize = AtomicUsize::new(0);

pub fn owned_dir(path: &Path, forbidden_mode: u32) -> io::Result<()> {
    let info = path.symlink_metadata()?;
    // SAFETY: geteuid takes no arguments and returns the process's effective user ID.
    let uid = unsafe { geteuid() };
    if !info.is_dir() || info.uid() != uid || info.mode() & forbidden_mode != 0 {
        return Err(io::Error::other("unsafe update directory"));
    }
    Ok(())
}

// Pacman opens the verified path after authorization, so another user must not be able to rename an ancestor.
pub(super) fn trusted_ancestry(path: &Path) -> io::Result<()> {
    // SAFETY: geteuid takes no arguments and returns the process's effective user ID.
    let uid = unsafe { geteuid() };
    for ancestor in path.ancestors() {
        let info = ancestor.symlink_metadata()?;
        let mode = info.mode();
        let trusted_owner = info.uid() == 0 || info.uid() == uid;
        let permits_rename = mode & 0o022 != 0 && mode & 0o1000 == 0;
        if !info.is_dir() || !trusted_owner || permits_rename {
            return Err(io::Error::other(
                "an update directory has an unsafe ancestor",
            ));
        }
    }
    Ok(())
}

pub fn make_tree(path: &Path, mode: u32) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(mode)
        .create(path)
}

pub fn cache() -> io::Result<PathBuf> {
    let base = crate::userfile::env_dir("XDG_CACHE_HOME")
        .or_else(|| crate::userfile::home().ok().map(|home| home.join(".cache")))
        .ok_or_else(|| io::Error::other("no user cache directory"))?;
    make_tree(&base, 0o700)?;
    let base = base.canonicalize()?;
    trusted_ancestry(&base)?;
    owned_dir(&base, 0o022)?;
    let path = base.join("flea-updates");
    match fs::DirBuilder::new().mode(0o700).create(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    owned_dir(&path, 0o077)?;
    Ok(path)
}

pub struct WorkDir {
    path: PathBuf,
    keep: bool,
}

impl WorkDir {
    pub fn new(parent: &Path) -> io::Result<Self> {
        for _ in 0..RESERVATION_ATTEMPTS {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".flea-update-{}-{id}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    if let Err(error) = fs::File::create_new(path.join(MARKER)) {
                        let _ = fs::remove_dir(&path);
                        return Err(error);
                    }
                    return Ok(Self { path, keep: false });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("could not reserve an update directory"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn keep(&mut self) {
        self.keep = true;
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep
            && self.path.is_absolute()
            && owned_dir(&self.path, 0o077).is_ok()
            && self
                .path
                .join(MARKER)
                .symlink_metadata()
                .is_ok_and(|meta| meta.is_file())
        {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn update_workdir_refuses_links_and_shared_storage() {
        let root = TestDir::new("update-cache");
        let dir = root.dir("cache");
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let link = root.join("link");
        symlink(&dir, &link).unwrap();
        assert!(owned_dir(&dir, 0o077).is_ok());
        assert!(owned_dir(&link, 0o077).is_err());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o770)).unwrap();
        assert!(owned_dir(&dir, 0o077).is_err());
        assert!(owned_dir(&dir, 0o022).is_err());
    }

    #[test]
    fn update_workdir_checks_parents_of_a_private_directory() {
        let root = TestDir::new("update-cache-parent");
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let parent = root.dir("shared");
        let private = root.dir("shared/private");
        fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o772)).unwrap();
        assert!(owned_dir(&private, 0o077).is_ok());
        assert!(trusted_ancestry(&private).is_err());
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o1772)).unwrap();
        assert!(trusted_ancestry(&private).is_ok());
    }

    #[test]
    fn update_workdir_cleans_its_marked_space_and_can_keep_a_handed_off_package() {
        let root = TestDir::new("update-workdir");
        let work = WorkDir::new(root.path()).unwrap();
        let path = work.path().to_path_buf();
        assert!(path.join(MARKER).is_file());
        drop(work);
        assert!(!path.exists());
        let mut work = WorkDir::new(root.path()).unwrap();
        let kept = work.path().to_path_buf();
        work.keep();
        drop(work);
        assert!(kept.is_dir());
    }
}
