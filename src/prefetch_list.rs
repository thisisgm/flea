// The recorded list: one header, the launch that wrote it, then the file ranges the next launch reads ahead.
use super::jobs::{advise_parts, Queue};
use super::{open_regular, Range, MAX_RANGES, MAX_RANGE_BYTES};
use std::fs;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub(super) const HEADER: &str = "flea-prefetch 2";
const MAX_LIST_BYTES: u64 = 1024 * 1024;
// The second line is "shell <pid> <starttime>", and a window that recorded itself adds "window" and these numbers.
const SHELL_FIELDS: usize = 3;
const WINDOW: &str = "window";
const WINDOW_NUMBERS: usize = 4;
// Where the driver and its libraries live: a package that replaces one changes this folder's time.
const LIBRARY_DIR: &str = "/usr/lib";

// A fifo left at the list's path would block a plain open before the window, so the open is the non-blocking one.
pub(super) fn read_bounded(list: &Path) -> Option<String> {
    crate::backend::regfile::read_text(list, MAX_LIST_BYTES).ok()
}

/// Queues every listed range, what the window maps first ahead of the rest. False when the list is not one for
/// `binary`. After an upgrade the binary's own ranges are out of date, so its segments are queued instead.
pub(super) fn queue(queue: &Queue, list: &Path, binary: &Path) -> bool {
    let binary = fs::canonicalize(binary).unwrap_or_else(|_| binary.to_path_buf());
    let Some(text) = read_bounded(list) else {
        return false;
    };
    let mut files = by_file(&text);
    if !files.iter().any(|(path, _)| Path::new(path) == binary) {
        return false;
    }
    if recorded_window(list) != window_identity(&binary) {
        files.retain(|(path, _)| Path::new(path) != binary);
        super::cold::queue_binary(queue, &binary);
    }
    queue_files(queue, files);
    true
}

/// Queues every listed range, whichever binary it was recorded for.
pub(super) fn queue_any(queue: &Queue, list: &Path) {
    if let Some(text) = read_bounded(list) {
        queue_files(queue, by_file(&text));
    }
}

type FileRanges = (String, Vec<(u64, u64)>);

// The ranges of one file are recorded together, so a change of path starts the next file.
fn by_file(text: &str) -> Vec<FileRanges> {
    let mut files: Vec<FileRanges> = Vec::new();
    for range in parse_list(text) {
        let part = (range.offset, range.length);
        match files.last_mut() {
            Some((path, parts)) if path == range.path => parts.push(part),
            _ => files.push((range.path.to_string(), vec![part])),
        }
    }
    files.sort_by_key(|(path, _)| rank(path));
    files
}

// The loader opens the driver and these two libraries while the window waits; the sort keeps the recorded order after them.
fn rank(path: &str) -> u8 {
    let name = path.rsplit('/').next().unwrap_or(path);
    let first = ["libvulkan_", "libstdc++.so", "libSPIRV-Tools.so"];
    let found = first.iter().position(|start| name.starts_with(start));
    found.unwrap_or(if name == "flea-gui" {
        first.len()
    } else {
        first.len() + 1
    }) as u8
}

fn queue_files(queue: &Queue, files: Vec<FileRanges>) {
    for (path, parts) in files {
        queue.first(move |queue| {
            if !queue.claim(Path::new(&path)) {
                return;
            }
            if let Some(file) = open_regular(&path) {
                advise_parts(queue, file, parts);
            }
        });
    }
}

pub(super) struct ListRange<'a> {
    pub(super) path: &'a str,
    pub(super) offset: u64,
    pub(super) length: u64,
}

// Sample input: "flea-prefetch 2\nshell 4242 1234567\n0 32768 /usr/lib/libQt6Qml.so.6.11.2\n1048576 4096 /usr/share/fonts/a b.ttf\n"
pub(super) fn parse_list(text: &str) -> Vec<ListRange<'_>> {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    for line in lines {
        let mut fields = line.splitn(3, ' ');
        let (Some(offset), Some(length), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let (Ok(offset), Ok(length)) = (offset.parse::<u64>(), length.parse::<u64>()) else {
            continue;
        };
        if !path.starts_with('/') || length == 0 || length > MAX_RANGE_BYTES {
            continue;
        }
        ranges.push(ListRange {
            path,
            offset,
            length,
        });
        if ranges.len() == MAX_RANGES {
            break;
        }
    }
    ranges
}

// Sample input: "flea-prefetch 2\nshell 4242 5561234\n0 4096 /usr/lib/libc.so.6\n"; the second line, which parse_list skips.
fn launch_line(list: &Path) -> Option<String> {
    let text = read_bounded(list)?;
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return None;
    }
    lines.next().map(str::to_string)
}

/// The launch that recorded the list. Sample output: "shell 4242 5561234".
pub(super) fn recorded_by(list: &Path) -> Option<String> {
    let line = launch_line(list)?;
    let fields: Vec<_> = line.split(' ').take(SHELL_FIELDS).collect();
    Some(fields.join(" "))
}

/// The window binary the list was recorded for. Sample output: "window 6612 1760000000 47185920 1759990000".
pub(super) fn recorded_window(list: &Path) -> Option<String> {
    let line = launch_line(list)?;
    Some(line[line.find(WINDOW)?..].to_string())
}

/// The same words for a binary on disk: inode, time, size, and the library folder's time. Its device number is left
/// out, because btrfs hands a subvolume a new one at each boot.
pub(super) fn window_identity(binary: &Path) -> Option<String> {
    let meta = fs::metadata(binary).ok()?;
    let libraries = fs::metadata(LIBRARY_DIR).map_or(0, |dir| dir.mtime().max(0));
    Some(format!(
        "{WINDOW} {} {} {} {libraries}",
        meta.ino(),
        meta.mtime().max(0),
        meta.len()
    ))
}

// The write AGENTS.md "Predictable path writes" describes: our own temp file, created exclusively at 0600, then a rename.
pub(super) fn write_list(list: &Path, shell: &str, ranges: &[Range]) {
    if !crate::persistdoc::replaceable(
        list,
        MAX_LIST_BYTES,
        format!("{HEADER}\n").as_bytes(),
        |bytes| std::str::from_utf8(bytes).is_ok_and(valid_list),
    ) {
        return;
    }
    let Some(dir) = list.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut text = format!("{HEADER}\n{shell}");
    for range in ranges {
        text.push_str(&format!(
            "\n{} {} {}",
            range.offset, range.length, range.path
        ));
    }
    text.push('\n');
    let tmp = PathBuf::from(format!("{}.{}.tmp", list.display(), std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut file| std::io::Write::write_all(&mut file, text.as_bytes()))
        .and_then(|()| fs::rename(&tmp, list));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn valid_list(text: &str) -> bool {
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return false;
    }
    lines.next().is_some_and(valid_launch)
        && lines.all(|line| {
            let mut parts = line.splitn(3, ' ');
            let mut number = || parts.next().and_then(|part| part.parse::<u64>().ok());
            number().is_some()
                && number().is_some_and(|length| length > 0 && length <= MAX_RANGE_BYTES)
                && parts.next().is_some_and(|path| path.starts_with('/'))
        })
}

fn valid_launch(line: &str) -> bool {
    let parts: Vec<_> = line.split(' ').collect();
    let numbers = |parts: &[&str]| parts.iter().all(|part| part.parse::<u64>().is_ok());
    let Some((shell, window)) = parts.split_at_checked(SHELL_FIELDS) else {
        return false;
    };
    shell[0] == "shell"
        && numbers(&shell[1..])
        && match window.split_first() {
            None => true,
            Some((name, rest)) => *name == WINDOW && rest.len() == WINDOW_NUMBERS && numbers(rest),
        }
}

#[cfg(test)]
#[path = "prefetch_list_tests.rs"]
mod tests;
