// Legacy previews keep flat paths; a specimen lands its full set of PNGs in one rename.
use crate::backend::fontinfo::render::{Ask, Batch, Specimen, SAMPLES};
use crate::backend::fontinfo::Facts;
use crate::backend::md5;
use crate::backend::thumbcache::uri_for;
pub(super) use flea::ui_logic_doc_preview::font::MAX_PNG_BYTES;
use flea::ui_logic_doc_preview::font::{INKED_SHEET_FILES, SPECIMEN_LINES};
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

mod images;
pub(super) use images::is_png;
use images::{native_set, samples, specimen_dir};

const CACHE_LEAF: &str = "flea/fonts";
// Count images across batches, including the original three-file previews.
const CACHE_MAX_FILES: usize = 900;
const CACHE_KEEP_FILES: usize = 600;
const CACHE_MAX_BYTES: u64 = 128 * 1024 * 1024;
const CACHE_KEEP_BYTES: u64 = 96 * 1024 * 1024;
const READER_GRACE: Duration = Duration::from_secs(2);
// A work folder older than this belongs to a backend that was killed mid-job.
const STALE_WORK: Duration = Duration::from_secs(600);
pub(super) const WORK_TAG: &str = "font";
// A look's file name is the key's md5 hex, a dash, the sample index and this suffix.
const KEY_HEX_LEN: usize = 32;
const LOOK_SUFFIX: &str = ".png";
const SET_SUFFIX: &str = ".specimen";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

pub(super) fn root() -> PathBuf {
    crate::userfile::cache_home().join(CACHE_LEAF)
}

const KEY_VERSION: &str = "font-specimens-static-v4\n";
const LEGACY_KEY_VERSION: &str = "font-specimens-v3\n";

// Use the requested text as the key so hits need no cmap scan.
pub(super) fn key(font: &Path, meta: &std::fs::Metadata, ask: &Ask) -> String {
    let version = match ask.options.as_ref().map(|options| &options.specimen) {
        Ok(Specimen::Legacy) => LEGACY_KEY_VERSION,
        _ => KEY_VERSION,
    };
    md5::hex(format!("{version}{}", stamp(font, meta, ask)).as_bytes())
}

fn identity(meta: &fs::Metadata) -> String {
    format!(
        "{}:{}:{}:{}.{}:{}.{}",
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec(),
    )
}

pub(super) fn stamp(font: &Path, meta: &std::fs::Metadata, ask: &Ask) -> String {
    let options = ask.options.as_ref().ok();
    let code_size = options
        .and_then(|options| options.code_size)
        .map_or_else(String::new, |px| format!("\ncodeSize:{px}"));
    let scale = options
        .and_then(|options| options.raster_scale)
        .map_or_else(String::new, |scale| format!("\nrasterScale:{scale}"));
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}{code_size}{scale}",
        uri_for(font),
        identity(meta),
        ask.fg,
        ask.bg,
        ask.sizes_csv(),
        options.map_or("look", |options| options.slot.name()),
        options.map_or("legacy", |options| options.specimen.name()),
        options.map_or_else(String::new, |options| options.specimen.inks_csv()),
        ask.text,
    )
}

pub(super) fn entry(root: &Path, key: &str, i: usize) -> PathBuf {
    root.join(format!("{}-{}{}", key, i, LOOK_SUFFIX))
}

// Check just the name first. A remote source check can outlast the grace period,
// so validate and refresh the batch under the prune lock only after it returns.
pub(super) fn lookup(
    root: &Path,
    key: &str,
    kind: &Specimen,
    stop: &dyn Fn() -> bool,
    verify: impl FnOnce() -> Result<Facts, String>,
) -> Result<Option<(Facts, Vec<PathBuf>)>, String> {
    let set = |batch: Batch| {
        specimen_dir(root, key, batch.count())
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir())
    };
    let batch = match kind.native_batch() {
        Some(batch) if set(batch) => Some(batch),
        Some(_) if set(Batch::Sample) => Some(Batch::Sample),
        _ if entry(root, key, 0)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file()) =>
        {
            None
        }
        _ => return Ok(None),
    };
    let facts = verify()?;
    let _lock = lock(root, stop).map_err(|err| err.to_string())?;
    let files = match batch {
        None => cached(root, key),
        Some(batch) => cached_specimen(root, key, batch),
    };
    Ok(files.map(|files| (facts, files)))
}

pub(super) fn cached(root: &Path, key: &str) -> Option<Vec<PathBuf>> {
    let files: Vec<PathBuf> = (0..SAMPLES).map(|i| entry(root, key, i)).collect();
    images::validate_and_touch_flat(&files)?;
    Some(files)
}

fn cached_specimen(root: &Path, key: &str, batch: Batch) -> Option<Vec<PathBuf>> {
    let count = batch.count();
    let dir = specimen_dir(root, key, count);
    let meta = dir.symlink_metadata().ok()?;
    if !meta.is_dir() {
        return None;
    }
    let files = samples(&dir, count);
    if !native_set(&files) {
        return None;
    }
    let now = SystemTime::now();
    if !recent(&meta, now, READER_GRACE / 2)
        && let Ok(directory) = open_dir(&dir)
    {
        // One best-effort timestamp per set, throttled by the grace window itself.
        let _ = directory.set_modified(now);
    }
    Some(files)
}

fn recent(meta: &fs::Metadata, now: SystemTime, window: Duration) -> bool {
    meta.modified()
        .is_ok_and(|time| now.duration_since(time).is_ok_and(|age| age < window))
}

pub(super) fn publish_specimen(
    root: &Path,
    key: &str,
    work: &Path,
    batch: Batch,
    stop: &dyn Fn() -> bool,
) -> io::Result<Vec<PathBuf>> {
    let count = batch.count();
    let from = samples(work, count);
    if !native_set(&from) || owned_set(work, count)?.len() != count {
        return Err(io::Error::other(
            "the font renderer did not draw a complete specimen",
        ));
    }
    let _lock = lock(root, stop)?;
    if let Some(hit) = cached_specimen(root, key, batch) {
        return Ok(hit);
    }
    let to = specimen_dir(root, key, count);
    check(stop)?;
    if to.symlink_metadata().is_ok() {
        remove_set(&to, count)?;
    }
    crate::backend::renamecompat::rename_exclusive(work, &to)?;
    prune_with_clock(root, SystemTime::now, Some(key));
    // Staging, verification or lock contention may already have used up the grace.
    if let Ok(dir) = open_dir(&to) {
        let _ = dir.set_modified(SystemTime::now());
    }
    Ok(samples(&to, count))
}

pub(super) fn publish_legacy(
    root: &Path,
    key: &str,
    drawn: &[PathBuf],
    stop: &dyn Fn() -> bool,
) -> io::Result<Vec<PathBuf>> {
    let _lock = lock(root, stop)?;
    let files = require_legacy(root, key)?;
    check(stop)?;
    let mut placed = Vec::new();
    for (from, to) in drawn.iter().zip(&files) {
        if is_png(to) {
            continue;
        }
        if let Err(error) = fs::rename(from, to) {
            for path in placed {
                let _ = fs::remove_file(path);
            }
            return Err(error);
        }
        placed.push(to);
    }
    prune_with_clock(root, SystemTime::now, Some(key));
    images::validate_and_touch_flat(&files)
        .ok_or_else(|| io::Error::other("the font preview cache is incomplete"))?;
    Ok(files)
}

pub(super) fn require_legacy(root: &Path, key: &str) -> io::Result<Vec<PathBuf>> {
    (0..SAMPLES)
        .map(|i| {
            let file = entry(root, key, i);
            crate::cachewrite::require(&file)?;
            Ok(file)
        })
        .collect()
}

fn open_dir(path: &Path) -> io::Result<File> {
    File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn check(stop: &dyn Fn() -> bool) -> io::Result<()> {
    if stop() {
        Err(io::Error::other("cancelled"))
    } else {
        Ok(())
    }
}

fn lock(root: &Path, stop: &dyn Fn() -> bool) -> io::Result<File> {
    let lock = open_dir(root)?;
    let deadline = Instant::now() + crate::uistore::LOCK_WAIT;
    loop {
        check(stop)?;
        if crate::uistore::try_lock_exclusive(&lock)? {
            return Ok(lock);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("the font preview cache is busy"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

// Sample input: b"0123456789abcdef0123456789abcdef-2.png", the key's hex digits, a dash, an index below SAMPLES, then the suffix.
fn name_index(name: &[u8], suffix: &[u8]) -> Option<usize> {
    let stem = name.strip_suffix(suffix)?;
    (stem.len() == KEY_HEX_LEN + 2
        && stem[..KEY_HEX_LEN]
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        && stem[KEY_HEX_LEN] == b'-'
        && stem[KEY_HEX_LEN + 1].is_ascii_digit())
    .then(|| usize::from(stem[KEY_HEX_LEN + 1] - b'0'))
}

fn is_look_name(name: &[u8]) -> bool {
    name_index(name, LOOK_SUFFIX.as_bytes()).is_some_and(|i| i < SAMPLES)
}

fn set_count(name: &[u8]) -> Option<usize> {
    name_index(name, SET_SUFFIX.as_bytes())
        .filter(|n| [SAMPLES, SPECIMEN_LINES, INKED_SHEET_FILES].contains(n))
}

fn owned_set(dir: &Path, count: usize) -> io::Result<Vec<(PathBuf, u64)>> {
    let foreign = || io::Error::other("a foreign font cache document was left unchanged");
    if !dir.symlink_metadata()?.is_dir() {
        return Err(foreign());
    }
    fs::read_dir(dir)?
        .map(|item| {
            let item = item?;
            let path = item.path();
            let meta = path.symlink_metadata()?;
            let name = item.file_name();
            let index = name.as_bytes();
            if let [digit, b'.', b'p', b'n', b'g'] = index
                && digit.is_ascii_digit()
                && usize::from(digit - b'0') < count
                && meta.is_file()
            {
                return Ok((path, meta.len()));
            }
            Err(foreign())
        })
        .collect()
}

fn remove_set(dir: &Path, count: usize) -> io::Result<()> {
    let files = owned_set(dir, count)?;
    for (path, _) in &files {
        crate::cachewrite::require(path)?;
    }
    for (path, _) in files {
        fs::remove_file(path)?;
    }
    fs::remove_dir(dir)
}

#[cfg(test)]
pub(super) fn prune(root: &Path) {
    let _lock = lock(root, &|| false).unwrap();
    prune_with_clock(root, SystemTime::now, None);
}

// Called under the publication lock. Never evict the batch being handed to the reader.
fn prune_with_clock(root: &Path, now: impl Fn() -> SystemTime, keep: Option<&str>) {
    let Ok(dir) = fs::read_dir(root) else {
        return;
    };
    let mut looks: Vec<(SystemTime, PathBuf, usize, u64, Option<usize>)> = Vec::new();
    let work_prefix = format!("{}{}-", crate::backend::archivework::WORK_PREFIX, WORK_TAG);
    for item in dir.flatten() {
        let name = item.file_name();
        let name = name.as_bytes();
        let path = item.path();
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        let Ok(when) = meta.modified() else { continue };
        if meta.is_file() && is_look_name(name) {
            looks.push((when, path, 1, meta.len(), None));
        } else if meta.is_dir() {
            if let Some(count) = set_count(name) {
                if let Ok(files) = owned_set(&path, count) {
                    let bytes = files.iter().map(|(_, size)| *size).sum();
                    looks.push((when, path, files.len(), bytes, Some(count)));
                }
            } else if work_name(name, work_prefix.as_bytes())
                && now().duration_since(when).is_ok_and(|age| age > STALE_WORK)
            {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
    let mut files: usize = looks.iter().map(|look| look.2).sum();
    let mut bytes = looks
        .iter()
        .fold(0u64, |total, look| total.saturating_add(look.3));
    if files <= CACHE_MAX_FILES && bytes <= CACHE_MAX_BYTES {
        return;
    }
    looks.sort_unstable();
    for (_, path, count, size, set) in looks {
        if let (Some(key), Some(name)) = (keep, path.file_name())
            && name.as_bytes().starts_with(key.as_bytes())
        {
            continue;
        }
        // Give the GUI time to open a recently handed out preview. The hard limits
        // still win when old entries alone cannot bring the cache under them.
        if files <= CACHE_MAX_FILES
            && bytes <= CACHE_MAX_BYTES
            && path
                .symlink_metadata()
                .is_ok_and(|meta| recent(&meta, now(), READER_GRACE))
        {
            continue;
        }
        let removed = match set {
            Some(count) => remove_set(&path, count).is_ok(),
            None => crate::cachewrite::allowed(&path) && fs::remove_file(&path).is_ok(),
        };
        if removed {
            files -= count;
            bytes -= size;
        }
        if files <= CACHE_KEEP_FILES && bytes <= CACHE_KEEP_BYTES {
            break;
        }
    }
}

fn work_name(name: &[u8], prefix: &[u8]) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    let mut fields = rest.split(|byte| *byte == b'-');
    let decimal = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
    fields.next().is_some_and(decimal)
        && fields.next().is_some_and(decimal)
        && fields.next().is_none()
}

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;
