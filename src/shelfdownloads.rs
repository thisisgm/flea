// The newest files in the download folder, the shelf's optional Downloads section. The directory is
// resolved the way the captures tray resolves its own: environment first, then user-dirs.dirs, then
// ~/Downloads. A missing folder is an empty section and never an error.
use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "shelfdownloads_cache.rs"]
mod cache;

// The same ceiling as the captures tray, because Settings offers one Show count for both sections.
pub const MAX_DOWNLOADS: usize = crate::captures::MAX_CAPTURES;
const DEFAULT_DOWNLOADS: usize = 3;

pub struct Download {
    pub path: String,
    pub mtime_ms: u64,
}

// The newest names in the folder, each behind its time in milliseconds.
type Newest = Vec<(u64, OsString)>;

#[cfg(test)]
thread_local! {
    static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub fn newest(count: usize) -> Vec<Download> {
    if count == 0 {
        return Vec::new();
    }
    newest_in(&download_dir(), count, &cache::file(), SystemTime::now())
}

// The card asks once a second, so the folder is read only when it has changed since the last answer. As
// many rows as the card can ever draw are kept, so another Show count reads nothing again either.
fn newest_in(dir: &Path, count: usize, held: &Path, now: SystemTime) -> Vec<Download> {
    if count == 0 || breaks_a_line(dir.as_os_str()) {
        return Vec::new();
    }
    // Taken before the scan, so a file that lands during it leaves the kept answer out of date.
    let Some(stamp) = cache::Stamp::of(dir) else { return Vec::new() };
    let best = cache::read(held, dir, &stamp).unwrap_or_else(|| {
        let Some(best) = scan(dir) else { return Vec::new() };
        cache::write(held, dir, &stamp, &best, now);
        best
    });
    best.into_iter()
        .take(count)
        .map(|(mtime_ms, name)| Download {
            path: flea::bytename::path_text(&dir.join(name)).into_owned(),
            mtime_ms,
        })
        .collect()
}

// A folder of thousands is read without holding or sorting them all: only the rows that can still be
// drawn are kept. None is a folder that could not be read, which is never worth keeping as an answer.
fn scan(dir: &Path) -> Option<Newest> {
    #[cfg(test)]
    SCANS.with(|scans| scans.set(scans.get() + 1));
    let entries = fs::read_dir(dir).ok()?;
    let mut best = Vec::with_capacity(MAX_DOWNLOADS + 1);
    for entry in entries.flatten() {
        // The directory already names the kind, so only a regular file costs a stat.
        if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = entry.file_name();
        if name.as_bytes().starts_with(b".") || breaks_a_line(&name) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        keep_newest(&mut best, MAX_DOWNLOADS, mtime_ms(&meta), name);
    }
    Some(best)
}

fn mtime_ms(meta: &fs::Metadata) -> u64 {
    let since = meta.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    since.map(|since| since.as_millis() as u64).unwrap_or(0)
}

// Newest first, then by name, and never more than `keep` of them.
fn keep_newest(best: &mut Newest, keep: usize, mtime_ms: u64, name: OsString) {
    let at = best.partition_point(|(held_ms, held)| {
        *held_ms > mtime_ms || (*held_ms == mtime_ms && *held <= name)
    });
    if at < keep {
        best.insert(at, (mtime_ms, name));
        best.truncate(keep);
    }
}

// The answer is one row per line, so a name holding a line break would write a row of its own.
fn breaks_a_line(name: &OsStr) -> bool {
    name.as_bytes().iter().any(|&b| b == b'\n' || b == b'\r')
}

fn download_dir() -> PathBuf {
    let env = std::env::var("XDG_DOWNLOAD_DIR").ok();
    let home = std::env::var("HOME").unwrap_or_default();
    let dir = crate::userfile::config_home().unwrap_or_else(|_| PathBuf::from(&home).join(".config"));
    let text = fs::read_to_string(dir.join("user-dirs.dirs")).unwrap_or_default();
    resolve_download(env.as_deref(), &home, &text)
}

// Split from download_dir so the fallback is pinned without touching the environment.
fn resolve_download(env: Option<&str>, home: &str, user_dirs: &str) -> PathBuf {
    if let Some(dir) = env.map(str::trim).filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = crate::captures::user_dirs_entry(user_dirs, "XDG_DOWNLOAD_DIR", home)
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    PathBuf::from(home).join("Downloads")
}

// flea shelf downloads [count] [--identity]: one line per file, newest first, the mtime, which file it is
// when asked, then the path.
pub fn command(rest: &[String]) -> i32 {
    let count = match rest.first() {
        None => DEFAULT_DOWNLOADS,
        Some(asked) => match asked.parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("flea: shelf downloads takes a count first, and {} is not one", asked);
                return 2;
            }
        },
    };
    let asked = crate::shelfidentity::asked(rest);
    for download in newest(count) {
        println!("{}", crate::shelfidentity::line(download.mtime_ms, &download.path, asked));
    }
    0
}

#[cfg(test)]
#[path = "shelfdownloads_tests.rs"]
mod tests;
