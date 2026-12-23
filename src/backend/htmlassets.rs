// The files an HTML preview may see: the styles, pictures, fonts and clips the page itself names, each inside its folder.
use super::super::{imagesize, regfile, sandbox::STATUS_FD};
use crate::oflags::O_NOFOLLOW;
use flea::forkjail::F_DUPFD_CLOEXEC;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Seek};
use std::iter::Peekable;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::str::Chars;

// More files than a page worth previewing names, and few enough that each can be its own mount and its own open descriptor.
const MAX_ASSETS: usize = 128;
// References read before the scan stops, so a page of a million dead links costs no more stats than this.
const MAX_REFERENCES: usize = 4096;
const MAX_CSS_BYTES: u64 = 1_048_576;
const MAX_CSS_TOTAL: usize = 8 * 1_048_576;
const HEADER_BYTES: u64 = 4096;
// The jail copies each file into its own memory, so a page's files together stay under this; it is also the largest file bwrap may write there.
pub const MAX_ASSET_TOTAL: u64 = 256 * 1_048_576;
// The longest character reference after its ampersand, "#x10FFFF;", with room for a few leading zeros.
const MAX_ENTITY: usize = 12;
// CSS Syntax 3 reads at most six hex digits after a backslash.
const MAX_ESCAPE_DIGITS: usize = 6;
// The longest address read, so an unclosed quote or bracket never costs a pass over the rest of the page.
const MAX_ADDRESS: usize = 4096;
const ATTRIBUTES: &[&str] = &[
    "src",
    "href",
    "xlink:href",
    "poster",
    "background",
    "srcset",
];
const KINDS: &[&str] = &[
    "css", "png", "jpg", "jpeg", "jfif", "gif", "webp", "avif", "bmp", "ico", "svg", "apng", "tif",
    "tiff", "woff", "woff2", "ttf", "otf", "eot", "mp4", "m4v", "mov", "webm", "ogv", "ogg", "mp3",
    "m4a", "wav", "flac",
];

unsafe extern "C" {
    fn fcntl(fd: i32, cmd: i32, ...) -> i32;
}

#[derive(Debug)]
pub struct Asset {
    // The checked file, held open at its first byte: whatever its name leads to later, the page gets this one.
    pub held: File,
    // Where the page's own address for it lands, relative to the page's folder.
    pub at: PathBuf,
}

// Every asset the page and its styles name, in the order they name them.
pub fn of(page: &[u8], folder: &Path) -> Vec<Asset> {
    let Ok(folder) = folder.canonicalize() else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(page);
    let mut found = Scan {
        folder,
        seen: HashSet::new(),
        assets: Vec::new(),
        bytes: 0,
    };
    let mut styles = VecDeque::new();
    let base = base_of(&text);
    for reference in attributes(&text).into_iter().chain(urls(&text)) {
        found.take(&base, &reference, &mut styles);
    }
    let mut read = 0;
    while let Some(sheet) = styles.pop_front() {
        let Asset { held, at } = &found.assets[sheet];
        let from = at.parent().unwrap_or(Path::new("")).to_path_buf();
        let Some(css) =
            start(held, MAX_CSS_BYTES + 1).filter(|css| css.len() as u64 <= MAX_CSS_BYTES)
        else {
            continue;
        };
        read += css.len();
        if read > MAX_CSS_TOTAL {
            break;
        }
        for reference in urls(&String::from_utf8_lossy(&css)) {
            found.take(&from, &reference, &mut styles);
        }
    }
    found.assets
}

struct Scan {
    folder: PathBuf,
    seen: HashSet<PathBuf>,
    assets: Vec<Asset>,
    bytes: u64,
}

impl Scan {
    fn take(&mut self, from: &Path, reference: &str, styles: &mut VecDeque<usize>) {
        if self.assets.len() >= MAX_ASSETS || self.seen.len() >= MAX_REFERENCES {
            return;
        }
        let Some(at) = relative(from, reference) else {
            return;
        };
        if !self.seen.insert(at.clone()) {
            return;
        }
        // A link may lead to another name, so the file it reaches answers every question its own name did.
        let Ok(file) = self.folder.join(&at).canonicalize() else {
            return;
        };
        let Ok(inside) = file.strip_prefix(&self.folder) else {
            return;
        };
        if hidden(inside) {
            return;
        }
        let Some((held, bytes)) = hold(&file) else {
            return;
        };
        if self.bytes.saturating_add(bytes) > MAX_ASSET_TOTAL {
            return;
        }
        self.bytes += bytes;
        if kind(&file).as_deref() == Some("css") {
            styles.push_back(self.assets.len())
        }
        self.assets.push(Asset { held, at });
    }
}

// Sample input: from "css", "../img/a%20b.png?v=2#top" answers "img/a b.png"; an address with a scheme, a root or a way out answers None.
fn relative(from: &Path, reference: &str) -> Option<PathBuf> {
    let path = reference
        .trim()
        .split(['?', '#'])
        .next()?
        .replace('\\', "/");
    if path.is_empty() || path.starts_with('/') || path.split('/').next()?.contains(':') {
        return None;
    }
    let bytes = crate::paths::percent_decode_bytes(&path);
    if bytes.contains(&0) {
        return None;
    }
    let mut at = PathBuf::new();
    for part in from.join(OsString::from_vec(bytes)).components() {
        match part {
            Component::Normal(name) => at.push(name),
            Component::CurDir => {}
            Component::ParentDir => {
                if !at.pop() {
                    return None;
                }
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!at.as_os_str().is_empty() && !hidden(&at)).then_some(at)
}

fn hidden(path: &Path) -> bool {
    path.components()
        .any(|part| part.as_os_str().as_encoded_bytes().starts_with(b"."))
}

fn kind(file: &Path) -> Option<String> {
    Some(file.extension()?.to_str()?.to_ascii_lowercase())
}

// Opens a resolved file and judges what it opened. A saved page keeps some pictures under names with no known ending, and those show what they are in their first bytes.
fn hold(file: &Path) -> Option<(File, u64)> {
    let (opened, meta) = regfile::open_if_regular_with_meta(file, O_NOFOLLOW).ok()?;
    let held = parked(opened.as_file())?;
    // O_NOFOLLOW guards the last name alone, so a folder swapped for a link since the path was resolved shows here.
    let here = std::fs::read_link(format!("/proc/self/fd/{}", held.as_raw_fd())).ok()?;
    let allowed = here == file
        && (kind(file).is_some_and(|kind| KINDS.contains(&kind.as_str()))
            || imagesize::from_header(&start(&held, HEADER_BYTES)?).is_some());
    allowed.then_some((held, meta.len()))
}

// The same open file above the jail's status descriptor, which the child puts in place over whatever has that number.
fn parked(file: &File) -> Option<File> {
    // SAFETY: fcntl reads the caller's open descriptor and answers a new one, or -1.
    let fd = unsafe { fcntl(file.as_raw_fd(), F_DUPFD_CLOEXEC, STATUS_FD + 1) };
    // SAFETY: a descriptor F_DUPFD_CLOEXEC just made has no other owner.
    (fd >= 0).then(|| unsafe { File::from_raw_fd(fd) })
}

// A file's first bytes, leaving it at its start, since the jail copies from wherever the descriptor stands.
fn start(mut held: &File, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    held.take(limit).read_to_end(&mut bytes).ok()?;
    held.rewind().ok()?;
    Some(bytes)
}

// Sample input: <base href="site/index.html"> answers "site"; a page without one is its own folder.
fn base_of(text: &str) -> PathBuf {
    let lower = text.to_ascii_lowercase();
    lower
        .find("<base")
        .and_then(|at| text[at..].split('>').next())
        .and_then(|tag| attributes(tag).into_iter().next())
        .and_then(|href| {
            let whole = relative(Path::new(""), &format!("{href}x"))?;
            Some(whole.parent()?.to_path_buf())
        })
        .unwrap_or_default()
}

// The values of every attribute that names a file, wherever it stands: reading one too many only binds a file the page already names.
fn attributes(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    // Where the last value read ends: an equals sign inside it names no attribute of its own, and no byte is read twice for one.
    let mut read = 0;
    for (at, _) in text.match_indices('=') {
        if at < read {
            continue;
        }
        let before = text[read..at].trim_end();
        let name = before
            .rfind(|c: char| !(c.is_ascii_alphabetic() || c == ':' || c == '-'))
            .map_or(before, |end| {
                &before[end + before[end..].chars().next().map_or(1, char::len_utf8)..]
            });
        let name = name.to_ascii_lowercase();
        let style = name == "style";
        if !style && !ATTRIBUTES.contains(&name.as_str()) {
            continue;
        }
        let (skipped, value) = near(&text[at + 1..]);
        let from = at + 1 + skipped;
        let (value, end) = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => match value[1..].split_once(quote) {
                Some((inside, _)) => (inside, from + inside.len() + 2),
                // Nothing closes it, so what follows may still name files; the next quote like it is out of reach, which bounds the second reading.
                None => (&value[1..], from + 1),
            },
            _ => {
                let word = value.split(|c: char| c.is_whitespace() || c == '>').next();
                let word = word.unwrap_or_default();
                (word, from + word.len())
            }
        };
        read = end;
        let value = unescaped(value);
        if style {
            out.extend(urls(&value));
        } else if name == "srcset" {
            out.extend(
                value
                    .split(',')
                    .filter_map(|one| Some(one.split_whitespace().next()?.to_string())),
            );
        } else {
            out.push(value);
        }
        if out.len() > MAX_REFERENCES {
            break;
        }
    }
    out
}

// What follows an attribute's equals sign or a url's bracket, as far as an address may run, and the whitespace skipped before it.
fn near(text: &str) -> (usize, &str) {
    let window = &text[..text.floor_char_boundary(MAX_ADDRESS)];
    let value = window.trim_start();
    (window.len() - value.len(), value)
}

// Sample input: `@import "a.css"; b { background: url( 'c.png' ) }` answers a.css and c.png.
fn urls(css: &str) -> Vec<String> {
    let lower = css.to_ascii_lowercase();
    let mut out = Vec::new();
    for (word, bare) in [("@import", false), ("url(", true)] {
        for (at, _) in lower.match_indices(word) {
            if out.len() > MAX_REFERENCES {
                break;
            }
            let (_, value) = near(&css[at + word.len()..]);
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => css_text(&value[1..], quote),
                _ if bare => css_text(value, ')'),
                _ => continue,
            };
            out.push(value.trim().to_string());
        }
    }
    out
}

// A CSS string or bare address up to its unescaped end. Sample input: `my\20 image.png")` up to '"' answers "my image.png".
fn css_text(css: &str, end: char) -> String {
    let mut out = String::new();
    let mut rest = css.chars().peekable();
    while let Some(c) = rest.next().filter(|c| *c != end) {
        if c == '\\' {
            out.extend(css_escape(&mut rest));
        } else {
            out.push(c);
        }
    }
    out
}

// What stands after a backslash: up to six hex digits and one whitespace, a line's end that joins two lines, or a character kept as it is.
fn css_escape(rest: &mut Peekable<Chars>) -> Option<char> {
    let (mut code, mut digits) = (0, 0);
    while digits < MAX_ESCAPE_DIGITS
        && let Some(digit) = rest.peek().and_then(|c| c.to_digit(16))
    {
        code = code * 16 + digit;
        digits += 1;
        rest.next();
    }
    let space = |c: &char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
    let next = if digits == 0 {
        rest.next()
    } else {
        rest.next_if(space)
    };
    // CSS counts a carriage return and its line feed as one line's end.
    if next == Some('\r') {
        rest.next_if_eq(&'\n');
    }
    if digits == 0 {
        return next.filter(|c| !matches!(c, '\n' | '\r' | '\x0c'));
    }
    let known = char::from_u32(code).filter(|c| *c != '\0');
    Some(known.unwrap_or(char::REPLACEMENT_CHARACTER))
}

// Sample input: "a&amp;b&#39;c" answers "a&b'c"; a reference it does not know stays as written.
fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Only this far, or a page of bare ampersands is read to its end once for each.
        let named = rest[..rest.floor_char_boundary(MAX_ENTITY + 1)]
            .find(';')
            .and_then(|end| Some((character(&rest[1..end])?, end)));
        let (character, end) = named.unwrap_or(('&', 0));
        out.push(character);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn character(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "lt" => Some('<'),
        "gt" => Some('>'),
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => digits.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}

#[cfg(test)]
#[path = "htmlassets_tests.rs"]
mod tests;
