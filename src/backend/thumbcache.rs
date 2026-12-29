use crate::backend::md5;
use std::fs::File;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

// This application's name in the shared cache's fail/ namespace, per the freedesktop thumbnail spec.
const APP_NAME: &str = "flea";
const LARGE_DIR: &str = "large";
const FAIL_DIR: &str = "fail";
const CACHE_DIR: &str = "thumbnails";
// The PNG text key a fail marker carries to name the thumbnailer table that made it; see AGENTS.md "Thumbnail cache".
pub const TABLE_KEY: &str = "X-Flea-Table";
const MTIME_KEY: &str = "Thumb::MTime";
// Every writer Flea has met puts its text chunks ahead of the image, inside the first page.
const HEAD_BYTES: usize = 4096;
// The bytes GLib leaves literal in a file URI, measured here across every printable ASCII byte, plus the "/" that separates components and is structure; see AGENTS.md "Thumbnail cache".
const URI_LITERAL: [bool; 256] = {
    let mut table = [false; 256];
    let mut b = 0;
    while b < table.len() {
        table[b] = (b as u8).is_ascii_alphanumeric();
        b += 1;
    }
    let punctuation = b"!$&'()*+,-./:=@_~";
    let mut i = 0;
    while i < punctuation.len() {
        table[punctuation[i] as usize] = true;
        i += 1;
    }
    table
};
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const CHUNK_LENGTH_BYTES: usize = 4;
const CHUNK_TYPE_BYTES: usize = 4;
const CHUNK_HEADER_BYTES: usize = CHUNK_LENGTH_BYTES + CHUNK_TYPE_BYTES;
const CHUNK_CRC_BYTES: usize = 4;

pub enum Hit {
    Ready(PathBuf),
    Failed,
    Miss,
}

pub struct Cache {
    root: PathBuf,
}

// The shared cache every desktop application on this box reads and writes.
pub fn default_root() -> PathBuf {
    crate::userfile::cache_home().join(CACHE_DIR)
}

impl Cache {
    pub fn new() -> Cache {
        Cache::at(default_root())
    }

    // A caller names the root so a test never writes markers into the operator's real cache.
    pub fn at(root: PathBuf) -> Cache {
        Cache { root }
    }

    // The published entries and the in-flight temps share this directory, and a shutdown sweep needs it without a URI.
    pub fn large_dir(&self) -> PathBuf {
        self.root.join(LARGE_DIR)
    }

    pub fn large_path(&self, uri: &str) -> PathBuf {
        self.large_path_for(uri, None)
    }

    pub fn fail_path(&self, uri: &str) -> PathBuf {
        self.fail_path_for(uri, None)
    }

    // Reviewed Trash objects keep separate immutable image paths; ordinary cache names stay standard.
    pub fn large_path_for(&self, uri: &str, identity: Option<&str>) -> PathBuf {
        self.large_dir().join(cache_name(uri, identity))
    }

    pub fn fail_path_for(&self, uri: &str, identity: Option<&str>) -> PathBuf {
        self.root
            .join(FAIL_DIR)
            .join(APP_NAME)
            .join(cache_name(uri, identity))
    }

    // Order matters: a recorded failure wins over a stale thumbnail; a marker naming another table or no table is retried.
    pub fn lookup(&self, path: &Path, mtime: i64, table: &str) -> Hit {
        self.lookup_for(path, mtime, table, None)
    }

    pub fn lookup_for(&self, path: &Path, mtime: i64, table: &str, identity: Option<&str>) -> Hit {
        let uri = uri_for(path);
        let name = cache_name(&uri, identity);
        let failed = self.root.join(FAIL_DIR).join(APP_NAME).join(&name);
        // A marker made under another table, or under none, is a miss, so the file is tried again.
        if let Some([stamped, made_by]) = entry_texts(&failed, [MTIME_KEY, TABLE_KEY])
            && stamped_mtime(stamped) == Some(mtime)
            && made_by.as_deref() == Some(table)
        {
            return Hit::Failed;
        }
        let large = self.root.join(LARGE_DIR).join(name);
        if let Some([stamped]) = entry_texts(&large, [MTIME_KEY])
            && stamped_mtime(stamped) == Some(mtime)
        {
            return Hit::Ready(large);
        }
        Hit::Miss
    }
}

fn cache_name(uri: &str, identity: Option<&str>) -> String {
    let key = md5::hex(uri.as_bytes());
    match identity {
        Some(identity) => format!("trash-{}-{}.png", key, md5::hex(identity.as_bytes())),
        None => format!("{}.png", key),
    }
}

fn stamped_mtime(text: Option<String>) -> Option<i64> {
    text.and_then(|text| text.parse().ok())
}

// One entry's text values. Its head answers alone unless a key's chunk, or the image it must precede, lies past it.
fn entry_texts<const N: usize>(path: &Path, keys: [&str; N]) -> Option<[Option<String>; N]> {
    let mut file = File::open(path).ok()?;
    let mut head = [0; HEAD_BYTES];
    let mut read = 0;
    while read < HEAD_BYTES {
        match file.read(&mut head[read..]) {
            Ok(0) => break,
            Ok(more) => read += more,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let texts = find_texts(&head[..read], keys);
    if read < HEAD_BYTES || !texts.contains(&Text::Cut) {
        return Some(texts.map(Text::value));
    }
    let mut bytes = head.to_vec();
    file.read_to_end(&mut bytes).ok()?;
    Some(find_texts(&bytes, keys).map(Text::value))
}

// Sample output, the key GNOME itself wrote for "CleanShot 2026-08-17 at 18.25.25@2x.png": file:///home/gm/Downloads/CleanShot%202026-08-17%20at%2018.25.25@2x.png, so the literal set is GLib's measured one and not RFC 3986 unreserved; see AGENTS.md "Thumbnail cache".
pub fn uri_for(path: &Path) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let bytes = path.as_os_str().as_bytes();
    let mut out = String::with_capacity(7 + bytes.len());
    out.push_str("file://");
    for &b in bytes {
        if URI_LITERAL[usize::from(b)] {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

// Sample input, a PNG chunk: 4 bytes big-endian length, 4 bytes type "tEXt", the payload "key\0value", 4 bytes CRC.
#[cfg(test)]
pub fn png_text(bytes: &[u8], key: &str) -> Option<String> {
    let [found] = find_texts(bytes, [key]);
    found.value()
}

#[cfg(test)]
fn find_text(bytes: &[u8], key: &str) -> Text {
    let [found] = find_texts(bytes, [key]);
    found
}

#[derive(Debug, PartialEq)]
enum Text {
    Found(String),
    Absent,
    // The bytes ended before the key or the image, so more of the file could still hold it.
    Cut,
}

impl Text {
    fn value(self) -> Option<String> {
        match self {
            Text::Found(value) => Some(value),
            Text::Absent | Text::Cut => None,
        }
    }
}

fn find_texts<const N: usize>(bytes: &[u8], keys: [&str; N]) -> [Text; N] {
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return std::array::from_fn(|_| Text::Absent);
    }
    let mut out: [Text; N] = std::array::from_fn(|_| Text::Cut);
    let mut remaining = N;
    let mut at = PNG_SIGNATURE.len();
    while remaining > 0 && at + CHUNK_HEADER_BYTES <= bytes.len() {
        let len =
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        let kind = &bytes[at + CHUNK_LENGTH_BYTES..at + CHUNK_HEADER_BYTES];
        // The header alone decides, since the image itself never fits the head.
        if kind == b"IDAT" || kind == b"IEND" {
            for slot in &mut out {
                if *slot == Text::Cut {
                    *slot = Text::Absent;
                }
            }
            return out;
        }
        let start = at + CHUNK_HEADER_BYTES;
        let end = match start.checked_add(len) {
            Some(e) if e <= bytes.len() => e,
            _ => return out,
        };
        // corner: only uncompressed tEXt is read, zTXt and iTXt are skipped; see AGENTS.md "Thumbnail cache".
        if kind == b"tEXt" {
            let payload = &bytes[start..end];
            if let Some(nul) = payload.iter().position(|b| *b == 0) {
                let name = &payload[..nul];
                for (i, key) in keys.iter().enumerate() {
                    if out[i] == Text::Cut && name == key.as_bytes() {
                        out[i] = String::from_utf8(payload[nul + 1..].to_vec())
                            .map_or(Text::Absent, Text::Found);
                        remaining -= 1;
                    }
                }
            }
        }
        at = end + CHUNK_CRC_BYTES;
    }
    out
}

#[cfg(test)]
#[path = "thumbcache_tests.rs"]
mod tests;
