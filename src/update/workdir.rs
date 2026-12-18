use crate::oflags::{O_DIRECTORY, O_NOFOLLOW};
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

unsafe extern "C" {
    fn geteuid() -> u32;
}

const MARKER: &str = ".flea-update-work";
const PREFIX: &str = ".flea-update-";
const LOCK_PROTOCOL: &[u8] = b"locked\n";
const TERMINAL_READY: &[u8] = b"ready\n";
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
        sweep(parent, remove_download)?;
        Self::new(parent)
    }

    // The caller holds the standalone install lock.
    pub fn sweep_stages(parent: &Path) -> io::Result<()> {
        sweep(parent, remove_stage)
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
                        fs::File::create_new(path.join(MARKER))?.write_all(LOCK_PROTOCOL)?;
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
                            let _ = fs::remove_file(path.join(MARKER));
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

    pub fn hand_off(&mut self, launch: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        self.hand_off_with_timeout(launch, TERMINAL_START_TIMEOUT)
    }

    fn hand_off_with_timeout(
        &mut self,
        launch: impl FnOnce() -> Result<(), String>,
        timeout: Duration,
    ) -> Result<(), String> {
        // Keep the marker inode readable even if sudo returns and the terminal removes it immediately.
        let marker = fs::File::open(self.marker())
            .map_err(|error| format!("could not open the terminal update marker: {error}"))?;
        launch()?;
        self.keep = true;
        let start = Instant::now();
        let mut ready = [0; TERMINAL_READY.len()];
        loop {
            match marker.read_exact_at(&mut ready, LOCK_PROTOCOL.len() as u64) {
                Ok(()) if ready.as_slice() == TERMINAL_READY => return Ok(()),
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {}
                Err(error) => {
                    return Err(format!("could not read terminal update readiness: {error}"))
                }
            }
            let remaining = timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err("the package update terminal did not signal readiness in time. Check for a late terminal before retrying".into());
            }
            std::thread::sleep(TERMINAL_READY_INTERVAL.min(remaining));
        }
    }
}

fn open_dir(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

fn sweep(parent: &Path, remove: fn(&Path) -> io::Result<()>) -> io::Result<()> {
    let boot = boot_time();
    for entry in fs::read_dir(parent)?.flatten() {
        if let Some(locking) = lock_protocol(&entry.file_name()) {
            let _ = prune(&entry.path(), locking, boot, remove);
        }
    }
    Ok(())
}

// Sample input: ".flea-update-99-1700000000000000000-0" (locked) or ".flea-update-99-0" (legacy).
fn lock_protocol(name: &OsStr) -> Option<bool> {
    let (pid, rest) = name.to_str()?.strip_prefix(PREFIX)?.split_once('-')?;
    let decimal = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    if !decimal(pid) {
        return None;
    }
    match rest.split_once('-') {
        Some((stamp, id)) if decimal(stamp) && decimal(id) => Some(true),
        None if decimal(rest) => Some(false),
        _ => None,
    }
}

// Sample input: a /proc/stat line of "btime 1765392000".
fn boot_time() -> Option<SystemTime> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let seconds = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .parse()
        .ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

fn prune(
    path: &Path,
    locking: bool,
    boot: Option<SystemTime>,
    remove: fn(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if !path.is_absolute() {
        return Ok(());
    }
    owned_dir(path, 0o077)?;
    let lock = open_dir(path)?;
    if !crate::uistore::try_lock_exclusive(&lock)? {
        return Ok(());
    }
    let marker = path.join(MARKER).symlink_metadata()?;
    if !marker.is_file() {
        return Ok(());
    }
    // Older names were used without flock, including while sudo waited for authorization.
    if !locking
        && !boot.is_some_and(|boot| {
            marker.modified().is_ok_and(|time| time < boot)
                && lock
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|time| time < boot)
        })
    {
        return Ok(());
    }
    remove(path)
}

fn remove_download(path: &Path) -> io::Result<()> {
    let mut package = None;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == MARKER {
            continue;
        }
        if package.is_some()
            || !(nightly_package(&name) || standalone_tarball(&name))
            || !entry.file_type()?.is_file()
        {
            return Ok(());
        }
        package = Some(entry.path());
    }
    if let Some(package) = package {
        fs::remove_file(package)?;
    }
    fs::remove_file(path.join(MARKER))?;
    fs::remove_dir(path)
}

fn remove_stage(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let expected = name == MARKER
            || (name == "current" && kind.is_symlink())
            || (kind.is_dir() && (name == "version" || bundle_root(&name)));
        if !expected {
            return Ok(());
        }
    }
    remove_marked_tree(path)
}

fn remove_marked_tree(path: &Path) -> io::Result<()> {
    // Keep the marker until the payload is gone so another sweep can finish interrupted cleanup.
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name() == MARKER {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    fs::remove_file(path.join(MARKER))?;
    fs::remove_dir(path)
}

// Sample input: "flea-nightly-0.4.4nightly.20261210.42-2-x86_64.pkg.tar.zst".
fn nightly_package(name: &OsStr) -> bool {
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

// Sample input: "flea-v0.4.4-nightly.20261210.42-linux-x86_64.tar.gz".
fn standalone_tarball(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix("flea-v")?.strip_suffix(".tar.gz"))
        .is_some_and(standalone_version)
}

// Sample input: "flea-0.4.4-nightly.20261210.42-linux-x86_64".
fn bundle_root(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix("flea-"))
        .is_some_and(standalone_version)
}

// Sample input: "0.4.4-nightly.20261210.42-linux-x86_64".
fn standalone_version(name: &str) -> bool {
    name.strip_suffix(std::env::consts::ARCH)
        .and_then(|name| name.strip_suffix("-linux-"))
        .and_then(super::version::Version::release)
        .is_some()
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
            let _ = remove_marked_tree(&self.path);
        }
    }
}

#[cfg(test)]
#[path = "workdir_tests.rs"]
mod tests;
