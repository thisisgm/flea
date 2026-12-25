// The last answer about the download folder, kept so the card's one-second poll costs the same in a
// folder of any size: one stat of the folder and one of each row, while the folder itself is unchanged.
use super::{keep_newest, mtime_ms, Newest, MAX_DOWNLOADS};
use crate::oflags::O_NOFOLLOW;
use flea::bytename::{is_refused, path_text, text_name};
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// The first line, so another layout is never read as this one, and the last, so a cut file is not either.
const VERSION: &str = "flea-downloads 1";
const END: &str = "end";
// Six names and one folder path at their longest are well under this.
const MAX_BYTES: u64 = 64 * 1024;
// A folder can change twice within one tick of its filesystem's clock, and FAT's is two seconds long, so
// an answer about a folder that has only just changed is not kept.
const SETTLED: Duration = Duration::from_secs(2);

// The folder as it was before it was read. Adding, renaming or removing a file moves its times.
#[derive(PartialEq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    pub(super) fn of(dir: &Path) -> Option<Stamp> {
        let meta = fs::metadata(dir).ok().filter(Metadata::is_dir)?;
        Some(Stamp {
            dev: meta.dev(),
            ino: meta.ino(),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
        })
    }

    fn settled(&self, now: SystemTime) -> bool {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        let changed = Duration::from_secs(self.mtime.0.max(self.ctime.0).max(0) as u64 + 1);
        now >= changed + SETTLED
    }
}

// Owner-only and gone with the session, or the user's own cache where the session names no such folder.
pub(super) fn file() -> PathBuf {
    let runtime = crate::gvfsprefetch::runtime_dir().filter(|dir| dir.is_absolute());
    runtime.unwrap_or_else(|| crate::userfile::cache_home().join("flea")).join("shelf-downloads")
}

// Sample text, everything above the rows, for a folder on device 66306:
// flea-downloads 1
// 66306 131 1766604000 12 1766604000 12 /home/gm/Downloads
fn head(dir: &Path, stamp: &Stamp) -> String {
    let (mtime, ctime) = (stamp.mtime, stamp.ctime);
    format!(
        "{VERSION}\n{} {} {} {} {} {} {}\n",
        stamp.dev, stamp.ino, mtime.0, mtime.1, ctime.0, ctime.1, path_text(dir)
    )
}

// None for anything but a whole answer about this very folder whose files are all still there. A row that
// went back in time may rank below a file that is not kept here, so it is no answer either.
pub(super) fn read(file: &Path, dir: &Path, stamp: &Stamp) -> Option<Newest> {
    let bytes = crate::backend::regfile::read_bytes(file, MAX_BYTES, O_NOFOLLOW).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let mut lines = text.strip_prefix(&head(dir, stamp))?.lines();
    let mut best = Vec::with_capacity(MAX_DOWNLOADS + 1);
    loop {
        let line = lines.next()?;
        if line == END {
            return Some(best);
        }
        let (dev, ino, was, name) = row(line)?;
        let meta = dir.join(&name).symlink_metadata().ok()?;
        let mtime = (meta.mtime(), meta.mtime_nsec());
        if !meta.is_file() || (meta.dev(), meta.ino()) != (dev, ino) || mtime < was {
            return None;
        }
        keep_newest(&mut best, MAX_DOWNLOADS, mtime_ms(&meta), name);
    }
}

// Sample input: "66306 140 1766603990 500 report final.pdf". Only a visible name of the folder's own is read.
fn row(line: &str) -> Option<(u64, u64, (i64, i64), OsString)> {
    let mut parts = line.splitn(5, ' ');
    let (dev, ino) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let was = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    let text = parts.next()?;
    if text.is_empty() || text.starts_with('.') || text.contains('/') || is_refused(text) {
        return None;
    }
    Some((dev, ino, was, text_name(text).into_owned()))
}

// A cache that cannot be written costs the next poll a scan and nothing else.
pub(super) fn write(file: &Path, dir: &Path, stamp: &Stamp, best: &Newest, now: SystemTime) {
    if !stamp.settled(now) {
        return;
    }
    let mut text = head(dir, stamp);
    for (_, name) in best {
        let Ok(meta) = dir.join(name).symlink_metadata() else { return };
        let (secs, nanos) = (meta.mtime(), meta.mtime_nsec());
        text.push_str(&format!("{} {} {secs} {nanos} {}\n", meta.dev(), meta.ino(), path_text(Path::new(name))));
    }
    text.push_str(END);
    text.push('\n');
    if let Some(parent) = file.parent()
        && crate::uistore::make_dir(parent).is_ok()
    {
        let _ = crate::uistore::replace(file, &text);
    }
}
