// The files an HTML preview may see: the styles, pictures, fonts and clips the page itself names, each inside its folder.
use super::super::{imagesize, regfile};
use crate::oflags::O_NOFOLLOW;
use std::collections::{HashSet, VecDeque};
use std::ffi::OsString;
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

// More files than a page worth previewing names, and few enough that each can be its own mount.
const MAX_ASSETS: usize = 128;
// References read before the scan stops, so a page of a million dead links costs no more stats than this.
const MAX_REFERENCES: usize = 4096;
const MAX_CSS_BYTES: u64 = 1_048_576;
const MAX_CSS_TOTAL: usize = 8 * 1_048_576;
const HEADER_BYTES: u64 = 4096;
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

#[derive(Debug, PartialEq, Eq)]
pub struct Asset {
    // The file itself, its links followed.
    pub file: PathBuf,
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
    };
    let mut styles = VecDeque::new();
    let base = base_of(&text);
    for reference in attributes(&text).into_iter().chain(urls(&text)) {
        found.take(&base, &reference, &mut styles);
    }
    let mut read = 0;
    while let Some((file, at)) = styles.pop_front() {
        let Some(css) = regfile::read_bytes(&file, MAX_CSS_BYTES, O_NOFOLLOW).ok() else {
            continue;
        };
        read += css.len();
        if read > MAX_CSS_TOTAL {
            break;
        }
        for reference in urls(&String::from_utf8_lossy(&css)) {
            found.take(
                at.parent().unwrap_or(Path::new("")),
                &reference,
                &mut styles,
            );
        }
    }
    found.assets
}

struct Scan {
    folder: PathBuf,
    seen: HashSet<PathBuf>,
    assets: Vec<Asset>,
}

impl Scan {
    fn take(&mut self, from: &Path, reference: &str, styles: &mut VecDeque<(PathBuf, PathBuf)>) {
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
        if hidden(inside) || !allowed(&file) {
            return;
        }
        if kind(&file).as_deref() == Some("css") {
            styles.push_back((file.clone(), at.clone()))
        }
        self.assets.push(Asset { file, at });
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

// A saved page keeps some pictures under names with no known ending, and those show what they are in their first bytes.
fn allowed(file: &Path) -> bool {
    if kind(file).is_some_and(|kind| KINDS.contains(&kind.as_str())) {
        return file.metadata().is_ok_and(|meta| meta.is_file());
    }
    let Ok(opened) = regfile::open_if_regular(file, O_NOFOLLOW) else {
        return false;
    };
    let mut head = Vec::new();
    opened.take(HEADER_BYTES).read_to_end(&mut head).is_ok()
        && imagesize::from_header(&head).is_some()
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
    for (at, _) in text.match_indices('=') {
        let before = text[..at].trim_end();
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
        let value = near(&text[at + 1..]);
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next(),
            _ => value.split(|c: char| c.is_whitespace() || c == '>').next(),
        };
        let value = unescaped(value.unwrap_or_default());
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

// What follows an attribute's equals sign or a url's bracket, as far as an address may run.
fn near(text: &str) -> &str {
    text[..text.floor_char_boundary(MAX_ADDRESS)].trim_start()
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
            let value = near(&css[at + word.len()..]);
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => value[1..].split(quote).next(),
                _ if bare => value.split(')').next(),
                _ => None,
            };
            // A backslash in CSS keeps the character after it as it is.
            out.extend(value.map(|value| value.trim().replace('\\', "")));
        }
    }
    out
}

// Sample input: "a&amp;b&#39;c" answers "a&b'c"; a reference it does not know stays as written.
fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest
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
