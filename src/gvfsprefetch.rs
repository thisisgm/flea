// The gvfs early listing adopts the launcher's gio output instead of spawning gio itself.
use crate::backend::gvfslist;
#[cfg(test)]
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(test)]
use std::time::Instant;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "gvfsprefetch_file.rs"]
mod file;
#[cfg(test)]
pub(crate) use file::adopt_in;
pub(crate) use file::adopt_matching_in;
#[cfg(test)]
use file::claimed_path;
use file::{publish, recognized};

// Launcher hands qs the prefetch file, path and launch start; empty is absent throughout.
pub const PREFETCH_ENV: &str = "FLEA_GVFS_PREFETCH";
pub const PATH_ENV: &str = "FLEA_GVFS_PATH";
pub const START_ENV: &str = "FLEA_GVFS_START";
// A published file older than this is refused, even one written after the launch.
const STALE_SECS: u64 = 10;
// Leftovers stop being adoptable long before this reaps them.
const SWEEP_SECS: u64 = 60;
// No dest and no claim this long after the launch means the child is gone.
const GRACE_SECS: u64 = 2;
// Wait between dest polls while the prefetch child is still enumerating.
const POLL_MS: u64 = 20;
// A 10k NAS listing is about a megabyte; anything past this is not gio's output.
const MAX_BYTES: u64 = 64 * 1024 * 1024;
// Sample gio failure outcome: "flea-gvfs-fail\n", never a valid listing line.
const FAIL_MARKER: &[u8] = b"flea-gvfs-fail\n";
// A prefetch is adopted once; this stops a second listing adopting a late arrival.
static CONSUMED: AtomicBool = AtomicBool::new(false);
// Two prepares in one process still name different files.
static NEXT: AtomicU64 = AtomicU64::new(0);

// std already links libc, so this symbol is declared here rather than taking a crate.
unsafe extern "C" {
    fn geteuid() -> u32;
}

// The one adoption the backend attempts: None unless the launcher named all three.
pub struct Prefetch {
    pub dest: PathBuf,
    pub path: String,
    pub start_ms: u64,
}

// Sample input: FLEA_GVFS_PATH "/run/user/1000/gvfs/smb-share:server=x,share=y/dir".
pub fn env_prefetch() -> Option<Prefetch> {
    env_prefetch_from(|name| std::env::var_os(name))
}

// Split so a test names the three values without writing this process's environment.
pub(crate) fn env_prefetch_from(
    get: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<Prefetch> {
    let dest = get(PREFETCH_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)?;
    let path = get(PATH_ENV)
        .filter(|v| !v.is_empty())
        .map(|v| flea::bytename::path_text(Path::new(&v)).into_owned())?;
    let start_ms = get(START_ENV)?.into_string().ok()?.parse::<u64>().ok()?;
    Some(Prefetch {
        dest,
        path,
        start_ms,
    })
}

// $XDG_RUNTIME_DIR/flea, or None when the session names none.
pub fn runtime_dir() -> Option<PathBuf> {
    runtime_dir_from(std::env::var_os("XDG_RUNTIME_DIR"))
}

// Split so a test names the session's runtime root without writing this process's environment.
pub(crate) fn runtime_dir_from(root: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let root = root.filter(|v| !v.is_empty())?;
    Some(PathBuf::from(root).join("flea"))
}

// A directory this user owns and only this user can enter; anything else refuses.
fn check_dir(dir: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(dir).map_err(|e| {
        format!(
            "gvfs prefetch dir {} could not be read ({:?})",
            dir.display(),
            e.kind()
        )
    })?;
    if meta.file_type().is_symlink() {
        return Err(format!("gvfs prefetch dir {} is a symlink", dir.display()));
    }
    if !meta.is_dir() {
        return Err(format!(
            "gvfs prefetch dir {} is not a directory",
            dir.display()
        ));
    }
    if meta.mode() & 0o777 != 0o700 {
        return Err(format!("gvfs prefetch dir {} is not 0700", dir.display()));
    }
    if meta.uid() != unsafe { geteuid() } {
        return Err(format!(
            "gvfs prefetch dir {} is not owned by this user",
            dir.display()
        ));
    }
    Ok(())
}

// Our own runtime dir, created when missing and refused when wrong; never repaired.
fn ensure_dir(dir: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(dir).is_err() {
        std::fs::create_dir_all(dir).map_err(|e| {
            format!(
                "gvfs prefetch dir {} could not be created ({:?})",
                dir.display(),
                e.kind()
            )
        })?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| {
            format!(
                "gvfs prefetch dir {} could not be made 0700 ({:?})",
                dir.display(),
                e.kind()
            )
        })?;
    }
    check_dir(dir)
}

// A previous launch's leftovers, reaped by age; best effort, so errors are ignored.
fn sweep_dir(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("gvfs-") {
            continue;
        }
        let path = entry.path();
        if !crate::persistdoc::replaceable(&path, MAX_BYTES, b"", recognized) {
            continue;
        }
        let keep = std::fs::symlink_metadata(&path)
            .ok()
            .filter(|meta| !meta.file_type().is_symlink() && meta.is_file())
            .and_then(|meta| meta.modified().ok())
            .and_then(|mtime| now.duration_since(mtime).ok())
            .is_some_and(|age| age <= Duration::from_secs(SWEEP_SECS));
        if !keep {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// The launcher's side: our dir, last leftovers gone, this launch's file named.
pub fn prepare(path: &str) -> Option<(PathBuf, u64)> {
    prepare_for(path, runtime_dir())
}

// Split so a test names the runtime dir without writing this process's environment.
pub(crate) fn prepare_for(path: &str, runtime: Option<PathBuf>) -> Option<(PathBuf, u64)> {
    // The full check starts a mount watch, a thread the launcher's exec would end before it was any use.
    if flea::gvfs_paths::plainly_local(path) || !gvfslist::is_gvfs(Path::new(path)) {
        return None;
    }
    prepare_in(runtime)
}

// Split so a test names the runtime dir without writing this process's environment.
pub(crate) fn prepare_in(dir: Option<PathBuf>) -> Option<(PathBuf, u64)> {
    let dir = dir?;
    // A refused runtime dir says why on stderr, then the launch lists the share itself.
    if let Err(e) = ensure_dir(&dir) {
        eprintln!("flea: {}, so the share lists without a head start", e);
        return None;
    }
    let now = SystemTime::now();
    sweep_dir(&dir, now);
    let start_ms = now.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dest = dir.join(format!(
        "gvfs-{}-{}-{}.list",
        std::process::id(),
        start_ms,
        n
    ));
    Some((dest, start_ms))
}

// The gio half the combined launch helper shares: the same call the backend would make, hidden included.
pub(crate) fn run_in(path: &str, dest: &Path, gio: &str, runtime: Option<&Path>) -> i32 {
    let Some(dir) = dest.parent() else {
        eprintln!("flea: gvfs prefetch destination has no parent directory");
        return 2;
    };
    // dest must be a fresh name inside our own runtime dir, never an arbitrary path.
    if Some(dir) != runtime {
        eprintln!(
            "flea: gvfs prefetch destination {} is not inside the runtime dir",
            dest.display()
        );
        return 2;
    }
    if !gvfslist::is_gvfs(Path::new(path)) {
        eprintln!("flea: gvfs prefetch needs a gvfs path, got {}", path);
        return 2;
    }
    if let Err(e) = check_dir(dir) {
        eprintln!("flea: {}", e);
        return 2;
    }
    match gvfslist::raw_output(path, gio, gvfslist::GIO_TIMEOUT) {
        Ok(bytes) => match publish(dest, &bytes) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("flea: {}", e);
                1
            }
        },
        Err(e) => {
            // A failed gio still publishes an outcome, so the backend stops waiting at once.
            let _ = publish(dest, FAIL_MARKER);
            eprintln!(
                "flea: gvfs prefetch for {} failed ({}), the window lists it itself",
                path, e
            );
            1
        }
    }
}

#[cfg(test)]
#[path = "gvfsprefetch_tests.rs"]
mod tests;
