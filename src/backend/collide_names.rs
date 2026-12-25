// Remote folder name index for conflict checks: reuses searchread's folder readers, conservative on case and Unicode.
use super::Table;
use crate::backend::gvfslist;
use crate::backend::iomount::{self, Pace};
use crate::backend::searchread::{
    self,
    gvfs::{self, GvfsRead},
    Directory, OpenDirectory, ReadOptions,
};
use std::cell::Cell;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{
    mpsc::{channel, RecvTimeoutError, Sender},
    Arc,
};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MIN_INDEX_BATCH: usize = 3;
const ROWS_PER_ITEM: usize = 2048;
const GVFS_BYTES_PER_ITEM: u64 = 8 * 1024;
const FUSE_BYTES_PER_ITEM: u64 = 16 * 1024;
// Keeps an sshfs read within its budget even at 150 ms and 1 MB/s (about 9,000 entries, 1.1 MB on the wire).
const MAX_FUSE_DIR_BYTES: u64 = 256 * 1024;
// A target read still bringing names after this stops, and each pasted file is checked by itself.
const TARGET_BUDGET: Duration = Duration::from_secs(3);
// The pace ends a quiet gio long before this; it only stops one that hangs while its server answers.
const GIO_LAST_RESORT: Duration = Duration::from_secs(600);

#[derive(Default)]
pub(crate) struct NameIndex {
    has_non_utf8: bool,
    exact: HashSet<Vec<u8>>,
    folded: HashSet<String>,
}

impl NameIndex {
    fn from_dir(dir: &Directory) -> Self {
        let mut idx = Self::default();
        for (name, _) in dir.entries() {
            let raw = name.as_bytes().to_vec();
            if let Ok(text) = std::str::from_utf8(&raw) {
                let trimmed = text.trim_end_matches(['.', ' ']);
                if trimmed.len() != text.len() && !trimmed.is_empty() {
                    idx.folded.insert(fold_key(trimmed));
                }
                idx.folded.insert(fold_key(text));
            } else {
                idx.has_non_utf8 = true;
            }
            idx.exact.insert(raw);
        }
        idx
    }

    pub(crate) fn may_contain(&self, leaf: &OsStr, dst: &Path, table: &Table) -> bool {
        if table.is_mountpoint(dst) || self.exact.contains(leaf.as_bytes()) {
            return true;
        }
        if self.exact.is_empty() {
            return false;
        }
        let Some(text) = leaf.to_str() else {
            return true;
        };
        // PHOTO~1.JPG from Windows, FJ2M5T~K.TXT from Samba's hash2.
        let short = text
            .as_bytes()
            .windows(2)
            .any(|w| w[0] == b'~' && w[1].is_ascii_alphanumeric());
        text.ends_with(['.', ' '])
            || short
            || (self.has_non_utf8 && !text.is_ascii())
            || self.folded.contains(&fold_key(text))
    }
}

// Conservative key across case-folding and Unicode-normalizing servers (catches NFC/NFD, ß/SS, ς/Σ, K/k, İ/i that casefold::key misses).
pub(crate) fn fold_key(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    use unicode_normalization::UnicodeNormalization;
    // Lower, upper, lower: the first step takes U+1E9E to ß, which only then becomes ss.
    let folded: String = s
        .nfkc()
        .flat_map(char::to_lowercase)
        .flat_map(char::to_uppercase)
        .flat_map(char::to_lowercase)
        .filter(|c| !ignorable(*c))
        .nfkc()
        .collect();
    folded.replace("i\u{307}", "i")
}

// Joiners, direction marks and variation selectors, which HFS+ leaves out when it compares names.
fn ignorable(c: char) -> bool {
    matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}')
}

// How long a server may stay silent, and how long a target read may go on bringing names.
#[derive(Clone, Copy)]
struct Clock {
    silence: Duration,
    budget: Duration,
}

fn clock() -> Clock {
    #[cfg(test)]
    if let Some(clock) = tests::held_clock() {
        return clock;
    }
    Clock {
        silence: iomount::CALL_DEADLINE,
        budget: TARGET_BUDGET,
    }
}

// sshfs fills a whole folder inside one syscall, so while no name comes, a question the server must answer resets the silence clock.
pub(crate) fn probe_while_reading(
    dir: &Path,
    beside: Option<PathBuf>,
    pace: &Arc<Pace>,
    every: Duration,
) -> Sender<()> {
    let (reading, ended) = channel::<()>();
    let (dir, pace) = (dir.to_path_buf(), Arc::clone(pace));
    let _ = std::thread::Builder::new().spawn(move || {
        while ended.recv_timeout(every) == Err(RecvTimeoutError::Timeout) && !pace.stopped() {
            if server_answers(&dir, beside.as_deref()) {
                pace.beat();
            }
        }
    });
    reading
}

// A lookup inside the folder being read waits for that read, so a name used once, which no cache holds, is looked up beside it.
// A mount's own root has nothing beside it: its attributes are asked for, which a cache answers for some seconds after a server goes silent.
fn server_answers(dir: &Path, beside: Option<&Path>) -> bool {
    let Some(beside) = beside else {
        // Follows a link: one stored on this disk would answer for a silent server.
        return dir.metadata().is_ok();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    match beside
        .join(format!(".flea-{}", now.as_nanos()))
        .symlink_metadata()
    {
        Ok(_) => true,
        Err(e) => e.kind() == ErrorKind::NotFound,
    }
}

// One remote folder read on a worker, which goes on while its server answers. A target read (max_rows) also stops past its rows or its budget.
// Err(()) means the mount is stuck, None that the names could not be read this way.
fn read_remote_dir(
    dir: &Path,
    table: &Table,
    max_rows: Option<usize>,
) -> Result<Option<Directory>, ()> {
    let Clock { silence, budget } = clock();
    let snap = table.snapshot();
    let gio = (gvfs::gvfs_class_in(dir, &snap.body) == Some("network")).then(gvfslist::gio_bin);
    let beside = dir
        .parent()
        .filter(|up| table.same_mount(up, dir))
        .map(Path::to_path_buf);
    let (owned, worker) = (dir.to_path_buf(), Arc::clone(&snap));
    let read = move |pace: &Arc<Pace>| {
        let _reading = probe_while_reading(&owned, beside, pace, silence / 5);
        let seen = Cell::new(0);
        let until = Cell::new(gio.as_ref().map(|_| Instant::now() + budget));
        let stop = |rows: usize| {
            if seen.replace(rows) != rows {
                pace.beat();
            }
            let now = Instant::now();
            // Giving up before the first name saves nothing: the per-file checks would wait for the same syscall.
            if rows > 0 && until.get().is_none() {
                until.set(Some(now + budget));
            }
            let late = until.get().is_some_and(|at| now >= at);
            pace.stopped() || max_rows.is_some_and(|max| rows > max || late)
        };
        if let Some(gio) = &gio {
            match gvfs::read_gvfs_rows(&owned, &worker.body, gio, GIO_LAST_RESORT, None, stop) {
                GvfsRead::Done(names) => return Ok(names),
                GvfsRead::TimedOut(e) => return Err(e),
                GvfsRead::Failed(e) if max_rows.is_some() => return Err(e),
                GvfsRead::Fallback if max_rows.is_some() => return Err(ErrorKind::Other.into()),
                GvfsRead::Failed(_) | GvfsRead::Fallback => {}
            }
        }
        searchread::read_interruptible(
            &owned,
            ReadOptions { follow: true },
            || stop(seen.get()),
            |rows| {
                #[cfg(test)]
                tests::hold_row(&owned);
                stop(rows);
            },
            |_| {
                #[cfg(test)]
                tests::hold_read(&owned);
                Ok(OpenDirectory::Read {
                    watch_failed: false,
                })
            },
        )
    };
    match iomount::call_paced_in(dir, &snap.table, "journal", silence, read) {
        // A source read keeps every name it got; a target read must be whole to say a name is absent.
        Ok(Ok(names)) if max_rows.is_none() || names.partial.is_none() => Ok(Some(names)),
        Err(_) if table.is_stuck(dir) => Err(()),
        _ => Ok(None),
    }
}

// Reads a remote folder's names once when cheaper than per-file stats; Err(()) means the mount is stuck.
// A pasted-into folder comes resolved, so the folder beside it is on its server and not where a link to it lies.
pub(crate) fn read_remote_names(
    dir: &Path,
    dir_size: Option<u64>,
    batch_len: usize,
    table: &Table,
) -> Result<Option<NameIndex>, ()> {
    if batch_len < MIN_INDEX_BATCH || !table.for_dir(dir) {
        return Ok(None);
    }
    let limit = if gvfs::gvfs_class_in(dir, table.body()) == Some("network") {
        (batch_len as u64).saturating_mul(GVFS_BYTES_PER_ITEM)
    } else {
        (batch_len as u64)
            .saturating_mul(FUSE_BYTES_PER_ITEM)
            .min(MAX_FUSE_DIR_BYTES)
    };
    if dir_size
        .or_else(|| table.dir_len(dir))
        .is_some_and(|sz| sz > limit)
    {
        return Ok(None);
    }
    #[cfg(test)]
    super::remote_tests::note_dir_read(dir);
    read_remote_dir(dir, table, Some(batch_len.saturating_mul(ROWS_PER_ITEM)))
        .map(|opt| opt.map(|d| NameIndex::from_dir(&d)))
}

// Reads a merging source folder's direct entries (name, is_dir); None only when it cannot be opened or its server went silent.
pub(crate) fn read_src_entries(dir: &Path, table: &Table) -> Option<Vec<(OsString, bool)>> {
    if !table.for_dir(dir) {
        return Some(
            std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|e| (e.file_name(), e.file_type().is_ok_and(|k| k.is_dir())))
                .collect(),
        );
    }
    let d = read_remote_dir(dir, table, None).ok()??;
    Some(
        d.entries()
            .map(|(n, is_dir)| (n.to_os_string(), is_dir))
            .collect(),
    )
}

#[cfg(test)]
#[path = "collide_names_tests.rs"]
mod tests;
