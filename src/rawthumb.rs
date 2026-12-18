// Direct BGRA handoff for freshly generated thumbnails over user-private tmpfs, bypassing PNG re-decode.
use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const PAK_MAGIC: &[u8; 8] = b"FLPAK01\0";
const PAK_HEADER_LEN: usize = 20;
const RAW_MAGIC: &[u8; 8] = b"FLRAW01\0";
const RAW_HEADER_LEN: usize = 40;
pub const MAX_DIM: u32 = 1024;
const MAX_BGRA_BYTES: usize = (MAX_DIM as usize) * (MAX_DIM as usize) * 4;
pub const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;
const MAX_PAK_BYTES: usize = PAK_HEADER_LEN + MAX_BGRA_BYTES + MAX_PNG_BYTES;
const MAX_HANDOFF_FILES: usize = 128;
const MAX_HANDOFF_BYTES: u64 = 32 * 1024 * 1024;
const LOCK_EX: i32 = 2;
const STALE_TMP_AGE: Duration = Duration::from_secs(60);
const MIN_STEM_LEN: usize = 32;
const MAX_STEM_LEN: usize = 64;
const DIR_NAME: &str = "flea-raw";
const TEMP_TRIES: usize = 8;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
static STARTUP_TRIMMED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn getuid() -> u32;
    fn flock(fd: i32, operation: i32) -> i32;
}

fn current_uid() -> u32 {
    // SAFETY: getuid() is a thread-safe syscall with no preconditions.
    unsafe { getuid() }
}

fn bgra_len(w: u32, h: u32) -> Option<usize> {
    if !(1..=MAX_DIM).contains(&w) || !(1..=MAX_DIM).contains(&h) {
        return None;
    }
    Some((w as usize) * (h as usize) * 4)
}

// Converts upright RGB or RGBA pixels to BGRA and packs them ahead of the PNG bytes.
pub fn pack_bgra_and_png(
    upright: &[u8],
    w: u32,
    h: u32,
    channels: usize,
    png: &[u8],
) -> Option<Vec<u8>> {
    let bgra_len = bgra_len(w, h)?;
    if !matches!(channels, 3 | 4)
        || upright.len() != bgra_len / 4 * channels
        || !(1..=MAX_PNG_BYTES).contains(&png.len())
    {
        return None;
    }
    let total = PAK_HEADER_LEN + bgra_len + png.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(PAK_MAGIC);
    out.extend_from_slice(&w.to_le_bytes());
    out.extend_from_slice(&h.to_le_bytes());
    out.extend_from_slice(&(bgra_len as u32).to_le_bytes());
    if channels == 4 {
        for px in upright.as_chunks::<4>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    } else {
        for px in upright.as_chunks::<3>().0 {
            out.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
    }
    out.extend_from_slice(png);
    Some(out)
}

// Format: "FLPAK01\0" | w:u32le | h:u32le | bgra_len:u32le | bgra[bgra_len] | png[...]
pub fn unpack_pak(bytes: &[u8]) -> Option<(u32, u32, &[u8], &[u8])> {
    if !(PAK_HEADER_LEN..=MAX_PAK_BYTES).contains(&bytes.len()) || &bytes[..8] != PAK_MAGIC {
        return None;
    }
    let w = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let h = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    let declared = u32::from_le_bytes(bytes[16..20].try_into().ok()?) as usize;
    if declared != bgra_len(w, h)? {
        return None;
    }
    let png_start = PAK_HEADER_LEN + declared;
    if !(1..=MAX_PNG_BYTES).contains(&bytes.len().checked_sub(png_start)?) {
        return None;
    }
    Some((w, h, &bytes[PAK_HEADER_LEN..png_start], &bytes[png_start..]))
}

fn owner_only(meta: &Metadata) -> bool {
    meta.uid() == current_uid() && meta.mode() & 0o077 == 0
}

fn private_dir(path: &Path) -> Option<()> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_dir() && owner_only(&meta)).then_some(())
}

fn handoff_dir(create: bool) -> Option<PathBuf> {
    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    if !runtime.is_absolute() {
        return None;
    }
    private_dir(&runtime)?;
    let dir = runtime.join(DIR_NAME);
    if create && !dir.exists() {
        let _ = DirBuilder::new().mode(0o700).create(&dir);
    }
    private_dir(&dir)?;
    Some(dir)
}

fn open_handoff(path: &Path) -> Option<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK)
        .open(path)
        .ok()
}

pub fn read_pak_file(path: &Path) -> Option<Vec<u8>> {
    let mut file = open_handoff(path)?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || !owner_only(&meta) || meta.len() > MAX_PAK_BYTES as u64 {
        return None;
    }
    let mut bytes = vec![0; meta.len() as usize];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn hex_stem(png_path: &Path) -> Option<&str> {
    let stem = png_path.file_stem()?.to_str()?;
    let valid = (MIN_STEM_LEN..=MAX_STEM_LEN).contains(&stem.len())
        && stem.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then_some(stem)
}

fn create_private_temp(dir: &Path, prefix: &str) -> Option<(PathBuf, File)> {
    let pid = std::process::id();
    for _ in 0..TEMP_TRIES {
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = dir.join(format!(".{prefix}-{pid}-{seq}.tmp"));
        if let Ok(file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(crate::oflags::O_NOFOLLOW)
            .open(&path)
        {
            return Some((path, file));
        }
    }
    None
}

fn lock_trim(dir: &Path) -> Option<File> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK)
        .open(dir.join(".trim.lock"))
        .ok()?;
    let meta = lock.metadata().ok()?;
    if !meta.is_file() || !owner_only(&meta) {
        return None;
    }
    loop {
        // SAFETY: lock owns the open regular file descriptor for the duration of flock.
        if unsafe { flock(lock.as_raw_fd(), LOCK_EX) } == 0 {
            return Some(lock);
        }
        if std::io::Error::last_os_error().kind() != ErrorKind::Interrupted {
            return None;
        }
    }
}

// Allocates a private tmpfs temp file for imgthumb's packed BGRA+PNG output.
pub fn exclusive_pak_temp() -> Option<PathBuf> {
    let dir = handoff_dir(true)?;
    if !STARTUP_TRIMMED.load(Ordering::Acquire) {
        let _lock = lock_trim(&dir)?;
        if !STARTUP_TRIMMED.load(Ordering::Relaxed) {
            trim_handoff_dir(&dir, 0)?;
            STARTUP_TRIMMED.store(true, Ordering::Release);
        }
    }
    let (path, _file) = create_private_temp(&dir, "pak").or_else(|| {
        reclaim_dir(&dir)?;
        create_private_temp(&dir, "pak")
    })?;
    Some(path)
}

pub fn reclaim_pressure() {
    if let Some(dir) = handoff_dir(false) {
        let _ = reclaim_dir(&dir);
    }
}

fn reclaim_dir(dir: &Path) -> Option<()> {
    let _lock = lock_trim(dir)?;
    trim_to(dir, 0, 0)
}

fn raw_path(dir: &Path, stem: &str, png_meta: &Metadata) -> PathBuf {
    dir.join(format!("{stem}-{}-{}.bgra", png_meta.dev(), png_meta.ino()))
}

// Use the metadata captured before the PNG rename, since another writer can replace that path.
pub fn publish_raw(final_png: &Path, meta: &Metadata, w: u32, h: u32, bgra: &[u8]) {
    let Some(stem) = hex_stem(final_png) else {
        return;
    };
    if bgra_len(w, h) != Some(bgra.len()) || !meta.is_file() {
        return;
    }
    let Some(dir) = handoff_dir(false) else {
        return;
    };
    let incoming_bytes = (RAW_HEADER_LEN + bgra.len()) as u64;
    if incoming_bytes > MAX_HANDOFF_BYTES {
        return;
    }
    let Some(_lock) = lock_trim(&dir) else {
        return;
    };
    if trim_handoff_dir(&dir, incoming_bytes).is_none() {
        return;
    }
    let Some((temp, mut file)) = create_private_temp(&dir, "raw") else {
        return;
    };
    let mut header = [0u8; RAW_HEADER_LEN];
    header[..8].copy_from_slice(RAW_MAGIC);
    header[8..12].copy_from_slice(&w.to_le_bytes());
    header[12..16].copy_from_slice(&h.to_le_bytes());
    header[16..24].copy_from_slice(&meta.dev().to_le_bytes());
    header[24..32].copy_from_slice(&meta.ino().to_le_bytes());
    header[32..40].copy_from_slice(&meta.len().to_le_bytes());
    if file.write_all(&header).is_err() || file.write_all(bgra).is_err() {
        drop(file);
        let _ = fs::remove_file(&temp);
        let _ = trim_to(&dir, 0, 0);
        return;
    }
    drop(file);
    let dest = raw_path(&dir, stem, meta);
    if fs::rename(&temp, &dest).is_err() {
        let _ = fs::remove_file(&temp);
    }
}

fn trim_handoff_dir(dir: &Path, incoming_bytes: u64) -> Option<()> {
    trim_to(
        dir,
        MAX_HANDOFF_FILES.saturating_sub(usize::from(incoming_bytes != 0)),
        MAX_HANDOFF_BYTES.saturating_sub(incoming_bytes),
    )
}

// Callers hold the trim lock. Consumers can unlink BGRA files without it.
fn trim_to(dir: &Path, max_count: usize, max_bytes: u64) -> Option<()> {
    let now = SystemTime::now();
    let mut entries = Vec::new();
    let mut total_bytes = 0u64;
    for entry in fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        let raw = name.ends_with(b".bgra");
        let temp =
            name.ends_with(b".tmp") && (name.starts_with(b".pak-") || name.starts_with(b".raw-"));
        if !raw && !temp {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => continue,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        if raw {
            total_bytes = total_bytes.saturating_add(meta.len());
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            entries.push((modified, entry.path(), meta.len()));
        } else if meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > STALE_TMP_AGE)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    let mut remaining = entries.len();
    if remaining <= max_count && total_bytes <= max_bytes {
        return Some(());
    }
    entries.sort_unstable();
    for (_, path, len) in entries {
        match fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(_) => continue,
        }
        remaining -= 1;
        total_bytes = total_bytes.saturating_sub(len);
        if remaining <= max_count && total_bytes <= max_bytes {
            return Some(());
        }
    }
    None
}

// Format: "FLRAW01\0" | w:u32le | h:u32le | dev:u64le | ino:u64le | png_len:u64le | bgra[w*h*4]
pub fn take_raw(png_path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let png_meta = fs::metadata(png_path).ok()?;
    if !png_meta.is_file() {
        return None;
    }
    let stem = hex_stem(png_path)?;
    let dir = handoff_dir(false)?;
    let raw_path = raw_path(&dir, stem, &png_meta);
    let mut file = open_handoff(&raw_path)?;
    fs::remove_file(&raw_path).ok()?;
    let raw_meta = file.metadata().ok()?;
    if !raw_meta.is_file() || !owner_only(&raw_meta) {
        return None;
    }
    let max_file = (RAW_HEADER_LEN + MAX_BGRA_BYTES) as u64;
    if raw_meta.len() < RAW_HEADER_LEN as u64 || raw_meta.len() > max_file {
        return None;
    }
    let mut header = [0u8; RAW_HEADER_LEN];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != RAW_MAGIC {
        return None;
    }
    let w = u32::from_le_bytes(header[8..12].try_into().ok()?);
    let h = u32::from_le_bytes(header[12..16].try_into().ok()?);
    let dev = u64::from_le_bytes(header[16..24].try_into().ok()?);
    let ino = u64::from_le_bytes(header[24..32].try_into().ok()?);
    let png_len = u64::from_le_bytes(header[32..40].try_into().ok()?);
    let expected = bgra_len(w, h)?;
    if raw_meta.len() != (RAW_HEADER_LEN + expected) as u64 {
        return None;
    }
    if png_meta.dev() != dev || png_meta.ino() != ino || png_meta.len() != png_len {
        return None;
    }
    let mut bgra = vec![0u8; expected];
    file.read_exact(&mut bgra).ok()?;
    Some((w, h, bgra))
}

#[cfg(test)]
#[path = "rawthumb_tests.rs"]
mod tests;
