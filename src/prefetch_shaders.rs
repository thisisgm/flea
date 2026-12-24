// Mesa's shader cache keeps one file per shader and reads the ones it needs one by one, so the ones this launch read are recorded.
use super::Range;
use std::fs;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

// Mesa names 256 folders by a shader key's first byte; these bound a walk of a cache other programs fill as well.
const MAX_DIRS: usize = 256;
const MAX_WALKED: usize = 16 * 1024;
// A launch reads about 60 of them, a few KB each.
const MAX_RECORDED: usize = 256;
const MAX_ENTRY_BYTES: u64 = 256 * 1024;
// cachestat(2), Linux 6.5, has one number on every architecture.
const SYS_CACHESTAT: libc::c_long = 451;

#[repr(C)]
struct CacheRange {
    offset: u64,
    length: u64,
}

// struct cachestat: cached, dirty, writeback, evicted and recently evicted pages.
type CacheCounts = [u64; 5];

/// The cache folder Mesa uses under the user's own cache folder, unless the operator moved it.
pub(super) fn dir(cache: &Path) -> PathBuf {
    let base = crate::userfile::env_dir("MESA_SHADER_CACHE_DIR");
    base.as_deref().unwrap_or(cache).join("mesa_shader_cache")
}

/// The entries in memory now, whole. Right after a launch on a cold cache those are the ones it read.
pub(super) fn resident(dir: &Path) -> Vec<Range> {
    resident_by(dir, |file, length| cached_pages(file, length) > 0)
}

fn resident_by(dir: &Path, cached: impl Fn(&fs::File, u64) -> bool) -> Vec<Range> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .take(MAX_DIRS)
        .filter_map(|entry| fs::read_dir(entry.path()).ok())
        .flat_map(|files| files.flatten())
        .take(MAX_WALKED)
        .filter_map(|entry| {
            let path = entry.path().to_str()?.to_owned();
            let file = super::open_regular(&path)?;
            let length = file.metadata().ok()?.len();
            let kept = length > 0 && length <= MAX_ENTRY_BYTES && cached(&file, length);
            kept.then_some(Range {
                path,
                offset: 0,
                length,
            })
        })
        .take(MAX_RECORDED)
        .collect()
}

// Zero where the kernel has no cachestat, so nothing is recorded there.
fn cached_pages(file: &fs::File, length: u64) -> u64 {
    let range = CacheRange { offset: 0, length };
    let mut counts: CacheCounts = [0; 5];
    // SAFETY: the descriptor is open for the whole call, and both structs are live and laid out as the kernel's.
    let asked = unsafe {
        libc::syscall(
            SYS_CACHESTAT,
            file.as_raw_fd(),
            &raw const range,
            &raw mut counts,
            0,
        )
    };
    if asked == 0 {
        counts[0]
    } else {
        0
    }
}

#[cfg(test)]
#[path = "prefetch_shaders_tests.rs"]
mod tests;
