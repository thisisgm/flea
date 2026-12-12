use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

extern "C" {
    fn geteuid() -> u32;
}

const MARKER: &str = ".flea-update-work";
const PREFIX: &str = ".flea-update-";
const TERMINAL_START_TIMEOUT: Duration = Duration::from_secs(10);
const TERMINAL_READY_INTERVAL: Duration = Duration::from_millis(25);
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
    _lock: fs::File,
    keep: bool,
}

impl WorkDir {
    pub fn download(parent: &Path) -> io::Result<Self> {
        owned_dir(parent, 0o077)?;
        for entry in fs::read_dir(parent)?.flatten() {
            if entry
                .file_name()
                .as_encoded_bytes()
                .starts_with(PREFIX.as_bytes())
            {
                let _ = prune(&entry.path());
            }
        }
        Self::new(parent)
    }

    pub fn new(parent: &Path) -> io::Result<Self> {
        // A terminal that starts after its directory was swept must not see a reused path.
        let stamp = SystemTime::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_nanos();
        for _ in 0..RESERVATION_ATTEMPTS {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("{PREFIX}{}-{stamp}-{id}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    let started = open_dir(&path).and_then(|lock| {
                        lock.lock_shared()?;
                        fs::File::create_new(path.join(MARKER))?;
                        Ok(lock)
                    });
                    match started {
                        Ok(lock) => {
                            return Ok(Self {
                                path,
                                _lock: lock,
                                keep: false,
                            });
                        }
                        Err(error) => {
                            let _ = fs::remove_dir(&path);
                            return Err(error);
                        }
                    }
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

    pub fn marker(&self) -> PathBuf {
        self.path.join(MARKER)
    }

    pub fn hand_off(&mut self) {
        self.keep = true;
        let marker = self.marker();
        let start = Instant::now();
        // Keep the shared lock until the terminal has taken its own or startup has timed out.
        while start.elapsed() < TERMINAL_START_TIMEOUT
            && fs::metadata(&marker).is_ok_and(|meta| meta.len() == 0)
        {
            std::thread::sleep(TERMINAL_READY_INTERVAL);
        }
    }
}

fn open_dir(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

fn prune(path: &Path) -> io::Result<()> {
    owned_dir(path, 0o077)?;
    let lock = open_dir(path)?;
    if !crate::uistore::try_lock_exclusive(&lock)? {
        return Ok(());
    }
    let marker = path.join(MARKER);
    if !marker.symlink_metadata()?.is_file() {
        return Ok(());
    }
    let mut package = None;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == MARKER {
            continue;
        }
        if package.is_some() || !nightly_package(&name) || !entry.file_type()?.is_file() {
            return Ok(());
        }
        package = Some(entry.path());
    }
    if let Some(package) = package {
        fs::remove_file(package)?;
    }
    fs::remove_file(marker)?;
    fs::remove_dir(path)
}

fn nightly_package(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| {
            name.strip_prefix("flea-nightly-")?
                .strip_suffix(".pkg.tar.zst")?
                .strip_suffix(std::env::consts::ARCH)?
                .strip_suffix('-')
        })
        .and_then(super::version::Version::package)
        .is_some_and(super::version::Version::is_nightly)
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep
            && self.path.is_absolute()
            && owned_dir(&self.path, 0o077).is_ok()
            && self
                .marker()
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
    fn update_workdir_cleans_its_marked_space() {
        let root = TestDir::new("update-workdir");
        let work = WorkDir::new(root.path()).unwrap();
        let path = work.path().to_path_buf();
        assert!(path.join(MARKER).is_file());
        drop(work);
        assert!(!path.exists());
    }

    #[test]
    fn update_workdir_sweep_preserves_active_downloads_and_reclaims_abandoned_packages() {
        let root = TestDir::new("update-handoff");
        let cache = root.dir("flea-updates");
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
        let asset = format!(
            "flea-nightly-0.4.4nightly.20261210.42-2-{}.pkg.tar.zst",
            std::env::consts::ARCH
        );
        let mut work = WorkDir::download(&cache).unwrap();
        let path = work.path().to_path_buf();
        fs::write(path.join(&asset), b"package").unwrap();
        let terminal = open_dir(&path).unwrap();
        terminal.lock_shared().unwrap();
        fs::write(work.marker(), b"ready").unwrap();
        work.hand_off();
        drop(work);
        let legacy = cache.join(".flea-update-99-0");
        fs::DirBuilder::new().mode(0o700).create(&legacy).unwrap();
        fs::write(legacy.join(MARKER), b"").unwrap();
        fs::write(legacy.join(&asset), b"old package").unwrap();
        drop(WorkDir::download(&cache).unwrap());
        assert_eq!(fs::read(path.join(&asset)).unwrap(), b"package");
        assert!(!legacy.exists());
        drop(terminal);
        drop(WorkDir::download(&cache).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn update_workdir_sweep_leaves_unmarked_dirs_links_and_other_files_alone() {
        let root = TestDir::new("update-prune");
        let cache = root.dir("flea-updates");
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
        let foreign = cache.join(".flea-update-other");
        fs::DirBuilder::new().mode(0o700).create(&foreign).unwrap();
        let marker = foreign.join(MARKER);
        let unrelated = foreign.join("other");
        fs::write(&unrelated, b"foreign").unwrap();
        let link = cache.join(".flea-update-link");
        symlink(&foreign, &link).unwrap();
        drop(WorkDir::download(&cache).unwrap());
        assert!(foreign.is_dir());
        fs::write(&marker, b"").unwrap();
        drop(WorkDir::download(&cache).unwrap());
        assert!(link.is_symlink());
        assert!(marker.is_file());
        assert_eq!(fs::read(&unrelated).unwrap(), b"foreign");
    }
}
