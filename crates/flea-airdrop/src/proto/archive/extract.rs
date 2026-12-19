//! The extraction rules: which archive entries a receiver writes, and where
//! (SEC-1-3, UP-7). They decide; the driver does the writing, inside a
//! staging directory.

use std::collections::HashSet;
use std::fmt;
use unicode_normalization::UnicodeNormalization;

use super::cpio::Entry;

/// A validated relative path: one or more components, none empty, `.` or
/// `..`, and none containing a separator, NUL, control character or bidi
/// override. Built for Windows, components must also be names Windows
/// creates as given (see `is_windows_name`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RelPath(Vec<String>);

/// Longest component and whole path accepted, in bytes.
const MAX_COMPONENT: usize = 255;
const MAX_PATH: usize = 1024;

impl RelPath {
    /// Parses an archive name or `FileBomPath`: `./a/b` or `a/b`. Absolute
    /// paths and `..` are refused (SEC-1).
    pub fn parse(name: &str) -> Result<Self, PathError> {
        let rest = name.strip_prefix("./").unwrap_or(name);
        if rest.is_empty() || name.len() > MAX_PATH {
            return Err(PathError(name.into()));
        }
        let components: Vec<String> = rest.split('/').map(|part| part.nfc().collect()).collect();
        if components.iter().all(|c| is_component(c)) {
            Ok(RelPath(components))
        } else {
            Err(PathError(name.into()))
        }
    }

    /// A single component, such as a `FileName`.
    pub fn file_name(name: &str) -> Result<Self, PathError> {
        let name: String = name.nfc().collect();
        if is_component(&name) {
            Ok(RelPath(vec![name]))
        } else {
            Err(PathError(name))
        }
    }

    pub fn components(&self) -> &[String] {
        &self.0
    }

    pub fn starts_with(&self, prefix: &RelPath) -> bool {
        self.0.starts_with(&prefix.0)
    }

    pub fn parent(&self) -> Option<RelPath> {
        (self.0.len() > 1).then(|| RelPath(self.0[..self.0.len() - 1].to_vec()))
    }

    pub fn last(&self) -> &str {
        &self.0[self.0.len() - 1]
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("/"))
    }
}

fn is_component(c: &str) -> bool {
    !c.is_empty()
        && c != "."
        && c != ".."
        && c.len() <= MAX_COMPONENT
        && !c
            .chars()
            .any(|ch| ch == '/' || ch == '\\' || ch.is_control() || is_bidi_control(ch))
        && (!cfg!(windows) || is_windows_name(c))
}

/// Bidi embeddings, overrides and isolates, which can make a name display as
/// something else (`photo\u{202e}gpj.exe` shows as `photoexe.jpg`). The
/// plain direction marks stay allowed: real names contain them.
fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether Windows creates a file by this name as given. A `:` makes a
/// drive-relative path (`C:x`) or names an NTFS alternate data stream, the
/// device names open the device whatever the extension, and a trailing dot or
/// space is silently stripped.
fn is_windows_name(c: &str) -> bool {
    let stem = c.split('.').next().unwrap_or(c).trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || port.is_some_and(|n| {
            matches!(n, "\u{b9}" | "\u{b2}" | "\u{b3}")
                || (n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        });
    !device && !c.ends_with(['.', ' ']) && !c.contains(['<', '>', ':', '"', '|', '?', '*'])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathError(pub String);

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsafe path {:?}", self.0)
    }
}

impl std::error::Error for PathError {}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Most entries in one archive.
    pub max_entries: u32,
    /// Most file data in one archive, uncompressed.
    pub max_total: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_entries: 4096,
            max_total: 16 << 30,
        }
    }
}

/// What to do with an archive entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// The `.` root entry: nothing to write.
    Root,
    Dir(RelPath),
    File(RelPath),
    /// An AppleDouble `._` sidecar holding a listed item's Finder metadata:
    /// read past its data, write nothing (UP-7a).
    Skip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Path(PathError),
    /// UP-7: not one of the items the `/Ask` listed.
    NotAsked(String),
    Duplicate(String),
    /// A symlink, device, FIFO or socket, or a file with hard links (SEC-1).
    Unsupported(String),
    TooManyEntries,
    TooLarge,
    BadRoot,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Path(e) => e.fmt(f),
            Error::NotAsked(name) => write!(f, "archive entry {name:?} wasn't in the /Ask"),
            Error::Duplicate(name) => write!(f, "archive entry {name:?} appears twice"),
            Error::Unsupported(name) => {
                write!(f, "archive entry {name:?} isn't a plain file or directory")
            }
            Error::TooManyEntries => f.write_str("archive has too many entries"),
            Error::TooLarge => f.write_str("archive is too large"),
            Error::BadRoot => f.write_str("bad archive root entry"),
        }
    }
}

impl std::error::Error for Error {}

impl From<PathError> for Error {
    fn from(e: PathError) -> Self {
        Error::Path(e)
    }
}

/// One item an accepted `/Ask` lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub path: RelPath,
    pub is_directory: bool,
    /// Advertised file size, or the sum of file data in an offered directory.
    pub size: Option<u64>,
}

/// Applies the rules to an archive's entries in order.
#[derive(Debug)]
pub struct Rules {
    allowed: Vec<Allowed>,
    limits: Limits,
    accepted_remaining: Option<u64>,
    item_remaining: Vec<Option<u64>>,
    seen: HashSet<RelPath>,
    destinations: HashSet<RelPath>,
    entries: u32,
    total: u64,
}

impl Rules {
    pub fn new(allowed: Vec<Allowed>, limits: Limits) -> Self {
        let accepted_remaining = allowed
            .iter()
            .try_fold(0u64, |sum, item| Some(sum.saturating_add(item.size?)));
        let item_remaining = allowed.iter().map(|item| item.size).collect();
        Rules {
            allowed,
            accepted_remaining,
            item_remaining,
            limits,
            seen: HashSet::new(),
            destinations: HashSet::new(),
            entries: 0,
            total: 0,
        }
    }

    pub fn check(&mut self, entry: &Entry) -> Result<Item, Error> {
        self.entries += 1;
        if self.entries > self.limits.max_entries {
            return Err(Error::TooManyEntries);
        }
        if entry.name == "." || entry.name == "./" {
            if !entry.is_dir() || entry.size != 0 {
                return Err(Error::BadRoot);
            }
            return Ok(Item::Root);
        }
        let path = RelPath::parse(&entry.name)?;
        let unsupported = || Error::Unsupported(entry.name.clone());
        // SEC-1: plain files and directories only. A file with other links is
        // a hard link, whose data may be in another entry.
        if !(entry.is_file() && entry.nlink <= 1 || entry.is_dir() && entry.size == 0) {
            return Err(unsupported());
        }
        let listed = self
            .allowed
            .iter()
            .any(|a| path == a.path && a.is_directory == entry.is_dir());
        let wrapped_file = self
            .allowed
            .iter()
            .any(|a| !a.is_directory && a.path.components().len() == 2 && path == a.path);
        let wrapper = !listed
            && entry.is_dir()
            && self.allowed.iter().any(|a| {
                !a.is_directory
                    && a.path.components().len() == 2
                    && a.path.parent().as_ref() == Some(&path)
            });
        let item = if wrapper || !listed && entry.is_file() && self.is_sidecar(&path) {
            Item::Skip
        } else if wrapped_file && entry.is_file() {
            Item::File(RelPath::file_name(path.last())?)
        } else if listed || self.is_inside_directory(&path) {
            if entry.is_dir() {
                Item::Dir(path.clone())
            } else {
                Item::File(path.clone())
            }
        } else {
            return Err(Error::NotAsked(entry.name.clone()));
        };
        if !self.seen.insert(path.clone()) {
            return Err(Error::Duplicate(entry.name.clone()));
        }
        if let Item::File(destination) | Item::Dir(destination) = &item
            && !self.destinations.insert(destination.clone())
        {
            return Err(Error::Duplicate(entry.name.clone()));
        }
        self.total = self.total.saturating_add(entry.size);
        if self.total > self.limits.max_total {
            return Err(Error::TooLarge);
        }
        // Skipped AppleDouble data still counts against the archive ceiling.
        if matches!(item, Item::File(_)) {
            debit(&mut self.accepted_remaining, entry.size)?;
            for (allowed, remaining) in self.allowed.iter().zip(&mut self.item_remaining) {
                if path == allowed.path || allowed.is_directory && path.starts_with(&allowed.path) {
                    debit(remaining, entry.size)?;
                }
            }
        }
        Ok(item)
    }

    /// Besides the listed items themselves, entries inside a listed directory
    /// are allowed.
    fn is_inside_directory(&self, path: &RelPath) -> bool {
        self.allowed
            .iter()
            .any(|a| a.is_directory && path.starts_with(&a.path) && *path != a.path)
    }

    /// `._name` next to an allowed `name`.
    fn is_sidecar(&self, path: &RelPath) -> bool {
        let Some(name) = path.last().strip_prefix("._") else {
            return false;
        };
        let Ok(mut target) = RelPath::file_name(name) else {
            return false;
        };
        if let Some(parent) = path.parent() {
            let mut components = parent.0;
            components.push(name.into());
            target = RelPath(components);
        }
        self.allowed
            .iter()
            .any(|a| target == a.path || a.is_directory && target.starts_with(&a.path))
    }
}

fn debit(remaining: &mut Option<u64>, size: u64) -> Result<(), Error> {
    if let Some(bytes) = remaining {
        *bytes = bytes.checked_sub(size).ok_or(Error::TooLarge)?;
    }
    Ok(())
}

/// SEC-2: the `n`th alternative to `name` when it's taken, as
/// `photo (1).jpg`. The extension stays last; dotfiles keep their dot.
pub fn collision_name(name: &str, n: u32) -> String {
    let suffix = format!(" ({n})");
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot + suffix.len() < MAX_COMPONENT => {
            name.split_at(dot)
        }
        _ => (name, ""),
    };
    let available = MAX_COMPONENT - suffix.len() - extension.len();
    let stem = &stem[..stem.floor_char_boundary(available.min(stem.len()))];
    format!("{stem}{suffix}{extension}")
}

#[cfg(test)]
mod tests;
