use super::*;
use crate::backend::listing::Listing;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Instant;

// The claim a reader renames dest to; a second reader finding it returns None at once.
pub(crate) fn claimed_path(dest: &Path) -> PathBuf {
    PathBuf::from(format!("{}.claimed", dest.display()))
}

// Best effort: only a regular file is ever truncated, so a fifo or device never blocks the scan.
fn shrink_claim(claimed: &Path) {
    if !std::fs::symlink_metadata(claimed)
        .map(|m| m.is_file())
        .unwrap_or(false)
    {
        return;
    }
    let flags = crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK;
    if let Ok(file) = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(flags)
        .open(claimed)
    {
        if file.metadata().map(|m| m.is_file()).unwrap_or(false) {
            let _ = file.set_len(0);
        }
    }
}

// The backend's first gvfs scan of the prefetched path adopts the file, in the runtime dir the caller names; else None.
pub(crate) fn adopt_matching_in(
    path: &str,
    hidden: bool,
    prefetch: &Prefetch,
    runtime: Option<&Path>,
) -> Option<(Listing, f64)> {
    if prefetch.path != path {
        return None;
    }
    if CONSUMED.swap(true, Ordering::SeqCst) {
        return None;
    }
    // corner: a listing still streaming 15 s after launch is re-listed by the scan; 10k NAS rows take about 1.1 s.
    let deadline = UNIX_EPOCH + Duration::from_millis(prefetch.start_ms) + gvfslist::GIO_TIMEOUT;
    adopt_in(
        path,
        hidden,
        &prefetch.dest,
        deadline,
        prefetch.start_ms,
        runtime,
    )
}

// Split so a test can name the launch start and runtime dir without touching the environment.
pub(crate) fn adopt_in(
    path: &str,
    hidden: bool,
    dest: &Path,
    deadline: SystemTime,
    start_ms: u64,
    runtime: Option<&Path>,
) -> Option<(Listing, f64)> {
    let t = Instant::now();
    // Only a file in our own runtime dir is this launch's; anything else is left exactly where it is.
    let dir = dest.parent()?;
    if Some(dir) != runtime || check_dir(dir).is_err() {
        return None;
    }
    let launch = UNIX_EPOCH + Duration::from_millis(start_ms);
    let claimed = claimed_path(dest);
    // A claimed sibling means another backend already took this launch's file.
    if std::fs::symlink_metadata(&claimed).is_ok() {
        return None;
    }
    // No dest and no claim long after the launch means the child is gone; do not wait out the deadline.
    if std::fs::symlink_metadata(dest).is_err()
        && SystemTime::now()
            .duration_since(launch)
            .unwrap_or(Duration::ZERO)
            > Duration::from_secs(GRACE_SECS)
    {
        return None;
    }
    loop {
        if std::fs::symlink_metadata(dest).is_ok() {
            break;
        }
        // A claim landing mid-wait means the other reader won the rename below.
        if std::fs::symlink_metadata(&claimed).is_ok() {
            return None;
        }
        if SystemTime::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(POLL_MS));
    }
    // Refused bytes stay at their original path, without a claim or truncation.
    let bytes = read_prefetch(dest, start_ms)?;
    let adopted = if bytes == FAIL_MARKER {
        None
    } else {
        let text = std::str::from_utf8(&bytes).ok()?;
        let remaining = deadline
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        let listing =
            gvfslist::build_listing_before(text, hidden, path, Instant::now() + remaining).ok()?;
        Some((listing, t.elapsed().as_secs_f64() * 1000.0))
    };
    // Atomic claim: only the rename winner adopts; the loser finds the claim above.
    if std::fs::rename(dest, &claimed).is_err() {
        return None;
    }
    shrink_claim(&claimed);
    adopted
}

// A listing cut short keeps whole rows up to its last newline, and a cut marker is a prefix of the marker.
pub(super) fn recognized(bytes: &[u8]) -> bool {
    let Some(end) = bytes.iter().rposition(|b| *b == b'\n') else {
        return FAIL_MARKER.starts_with(bytes);
    };
    bytes == FAIL_MARKER
        || std::str::from_utf8(&bytes[..=end]).is_ok_and(|text| {
            text.lines()
                .all(|line| gvfslist::parse_line(line, true).is_ok())
        })
}

// The checks a reader applies before trusting a file it did not write itself; adopt_in has checked its dir.
fn read_prefetch(dest: &Path, start_ms: u64) -> Option<Vec<u8>> {
    let meta = std::fs::symlink_metadata(dest).ok()?;
    // A planted symlink is refused rather than followed; the open below repeats the refusal.
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    if meta.uid() != unsafe { geteuid() } {
        return None;
    }
    let mtime = meta.modified().ok()?;
    let launch = UNIX_EPOCH + Duration::from_millis(start_ms);
    // Older than the launch is a previous launch's leftover, swept but not yet gone.
    if mtime < launch {
        return None;
    }
    // Freshness against a clock read after the wait; a future mtime reads as age zero.
    let age = SystemTime::now()
        .duration_since(mtime)
        .unwrap_or(Duration::ZERO);
    if age > Duration::from_secs(STALE_SECS) {
        return None;
    }
    if meta.len() > MAX_BYTES {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(crate::oflags::O_NOFOLLOW)
        .open(dest)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    use std::io::Read;
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    Some(bytes)
}

// Our own temp file, created exclusively at 0600, then a rename; readers never see a partial.
pub(super) fn publish(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = PathBuf::from(format!("{}.{}.tmp", dest.display(), std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .map_err(|e| {
            format!(
                "gvfs prefetch temp {} could not be created ({:?})",
                tmp.display(),
                e.kind()
            )
        })
        .and_then(|mut file| {
            use std::io::Write;
            file.write_all(bytes).map_err(|e| {
                format!(
                    "gvfs prefetch temp {} could not be written ({:?})",
                    tmp.display(),
                    e.kind()
                )
            })
        })
        .and_then(|()| {
            std::fs::hard_link(&tmp, dest)
                .and_then(|()| std::fs::remove_file(&tmp))
                .map_err(|e| {
                    format!(
                        "gvfs prefetch {} could not be published ({:?})",
                        dest.display(),
                        e.kind()
                    )
                })
        });
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}
