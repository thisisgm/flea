// The captures Omarchy has just taken, which is the one file a shelf is most often asked to hand
// onward. The directories resolve exactly the way omarchy-capture-screenshot and
// omarchy-capture-screenrecording resolve them: the environment first, then ~/.config/user-dirs.dirs,
// then the defaults. ShelfEmpty rule 4: a missing directory is an empty tray and never an error.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const SCREENSHOT_PREFIX: &str = "screenshot-";
const SCREENSHOT_SUFFIX: &str = ".png";
const RECORDING_PREFIX: &str = "screenrecording-";
const RECORDING_SUFFIX: &str = ".mp4";
// ShelfEmpty rule 7: the tray is a setting between none and six, so this is the ceiling it can ask for.
pub const MAX_CAPTURES: usize = 6;
// What a person who names neither argument gets. The card always names both, from its own setting.
const DEFAULT_CAPTURES: usize = 3;

pub struct Capture {
    pub path: String,
    pub mtime_ms: u64,
}

// Directive 59: which kinds the tray lists is Settings' own answer, so the caller names them.
pub fn newest(count: usize, screenshots: bool, recordings: bool) -> Vec<Capture> {
    newest_in(&screenshot_dir(), &recording_dir(), count, screenshots, recordings)
}

// The gate itself, with both directories handed in, so a test drives the kinds rule rather than
// this box's own Pictures and Videos.
pub fn newest_in(shots: &Path, clips: &Path, count: usize, screenshots: bool, recordings: bool) -> Vec<Capture> {
    let mut found = Vec::new();
    if screenshots {
        collect(shots, SCREENSHOT_PREFIX, SCREENSHOT_SUFFIX, &mut found);
    }
    if recordings {
        collect(clips, RECORDING_PREFIX, RECORDING_SUFFIX, &mut found);
    }
    newest_of(found, count)
}

// The merge and the cut, kept apart from the filesystem so a test can hand it its own entries.
pub fn newest_of(mut found: Vec<Capture>, count: usize) -> Vec<Capture> {
    found.sort_by(|a, b| b.mtime_ms.cmp(&a.mtime_ms).then_with(|| a.path.cmp(&b.path)));
    found.truncate(count.min(MAX_CAPTURES));
    found
}

// Only the names the capture scripts write: a shelf tray is not a listing of the pictures directory.
pub fn collect(dir: &Path, prefix: &str, suffix: &str, found: &mut Vec<Capture>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(prefix) || !name.ends_with(suffix) {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue,
        };
        if !meta.is_file() {
            continue;
        }
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_millis() as u64)
            .unwrap_or(0);
        found.push(Capture { path: entry.path().to_string_lossy().to_string(), mtime_ms });
    }
}

fn screenshot_dir() -> PathBuf {
    resolve("OMARCHY_SCREENSHOT_DIR", "XDG_PICTURES_DIR", "Pictures")
}

fn recording_dir() -> PathBuf {
    resolve("OMARCHY_SCREENRECORD_DIR", "XDG_VIDEOS_DIR", "Videos")
}

fn resolve(own: &str, xdg: &str, fallback: &str) -> PathBuf {
    if let Some(dir) = std::env::var(own).ok().filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var(xdg).ok().filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let home = std::env::var("HOME").unwrap_or_default();
    if let Some(dir) = user_dirs_entry(&read_user_dirs(&home), xdg, &home) {
        return PathBuf::from(dir);
    }
    PathBuf::from(home).join(fallback)
}

fn read_user_dirs(home: &str) -> String {
    let dir = crate::userfile::config_home().unwrap_or_else(|_| PathBuf::from(home).join(".config"));
    fs::read_to_string(dir.join("user-dirs.dirs")).unwrap_or_default()
}

// Sample input, one line of ~/.config/user-dirs.dirs, which the capture scripts source as shell:
// XDG_PICTURES_DIR="$HOME/Pictures"
pub fn user_dirs_line(line: &str, home: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    let value = value.trim().trim_matches('"');
    if value.is_empty() {
        return None;
    }
    Some((name.trim().to_string(), value.replace("$HOME", home)))
}

pub fn user_dirs_entry(text: &str, key: &str, home: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            continue;
        }
        let Some((name, _)) = trimmed.split_once('=') else { continue };
        if name.trim() != key {
            continue;
        }
        // The named key is the answer even when its value is empty, and an empty one is no directory.
        return user_dirs_line(line, home).map(|(_, value)| value);
    }
    None
}

// flea shelf captures [count] [both|screenshots|recordings] [--identity]: one line per capture, newest
// first, the mtime, which file it is when asked, then the path.
pub fn command(rest: &[String]) -> i32 {
    let count = match rest.first() {
        None => DEFAULT_CAPTURES,
        Some(asked) => match asked.parse::<usize>() {
            Ok(n) => n,
            // Refused rather than defaulted: a word here would slide the kinds argument along and
            // answer with both kinds at the default count, which is not what was asked for.
            Err(_) => {
                eprintln!("flea: shelf captures takes a count first, and {} is not one", asked);
                return 2;
            }
        },
    };
    let kinds = rest.get(1).map(String::as_str).unwrap_or("both");
    if !matches!(kinds, "both" | "screenshots" | "recordings") {
        eprintln!("flea: shelf captures takes both, screenshots or recordings, and {} is none of them", kinds);
        return 2;
    }
    let screenshots = kinds == "both" || kinds == "screenshots";
    let recordings = kinds == "both" || kinds == "recordings";
    let asked = crate::shelfidentity::asked(rest);
    for capture in newest(count, screenshots, recordings) {
        println!("{}", crate::shelfidentity::line(capture.mtime_ms, &capture.path, asked));
    }
    0
}

#[cfg(test)]
#[path = "captures_tests.rs"]
mod tests;
