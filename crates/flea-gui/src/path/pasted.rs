//! Clipboard contents pasted outside a text field, read as one local path; the window and the chooser share it and check what it names off the UI thread.
use flea::{
    bytename,
    ui_logic_file_clipboard::{parse_flea, parse_gnome, parse_kde_cut, FLEA, GNOME, KDE_CUT},
};
use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

// PATH_MAX is 4096 bytes and Copy As Quoted can spell each one as \xXX, so longer text is no path; a file:// line is shorter at %XX.
const LONGEST: usize = 4 * 4096 + "$''\r\n".len();

/// What one clipboard offer holds, in paste order: copied files, then an image, then text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// The one copied file; several name no single place.
    File(String),
    Image,
    Text(String),
    Nothing,
}

/// Reads the offer's sizes before its text, so a huge selection is never joined on the UI thread.
pub(crate) fn offer(item: &ClipboardItem) -> Offer {
    let copied = item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(files) => files.paths().first().map(|file| (file, files)),
        _ => None,
    });
    if let Some((file, files)) = copied {
        return if files.paths().len() == 1 {
            Offer::File(bytename::path_text(file).into_owned())
        } else {
            Offer::Nothing
        };
    }
    // GPUI fetches the text of a mixed offer and only names its image, so the offered types decide.
    let image = item.entries().iter().any(|entry| match entry {
        ClipboardEntry::Image(_) => true,
        ClipboardEntry::Mime(payload) => payload
            .offered_types()
            .iter()
            .any(|mime| mime.starts_with("image/")),
        _ => false,
    });
    if image {
        return Offer::Image;
    }
    let held: usize = item
        .entries()
        .iter()
        .map(|entry| match entry {
            ClipboardEntry::String(text) => text.text().len(),
            _ => 0,
        })
        .sum();
    if held > LONGEST {
        return Offer::Nothing;
    }
    item.text().map_or(Offer::Nothing, Offer::Text)
}

/// The offer's PNG, where GPUI fetched it.
pub(crate) fn png(item: &ClipboardItem) -> Option<&[u8]> {
    item.entries().iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) if image.format == ImageFormat::Png => Some(&*image.bytes),
        _ => None,
    })
}

/// Whether two reads returned the same offer. An unfetched PNG may differ behind equal text, but GPUI holds one offer's bytes once, so there the bytes must be the very same ones.
pub(crate) fn same(own: &ClipboardItem, now: &ClipboardItem) -> bool {
    let held = |item: &ClipboardItem| -> Vec<Arc<[u8]>> {
        let payloads = item.entries().iter().filter_map(|entry| match entry {
            ClipboardEntry::Mime(payload) => Some(payload.representations()),
            _ => None,
        });
        payloads
            .flatten()
            .map(|kept| kept.bytes().clone())
            .collect()
    };
    let (first, then) = (held(own), held(now));
    if png(own).is_some() || first.is_empty() {
        return own == now;
    }
    first.len() == then.len()
        && first
            .iter()
            .zip(&then)
            .all(|(own, now)| Arc::ptr_eq(own, now))
}

/// Whether the offer is the one the backend read as these files: its token names it, else its files and its cut do.
pub(crate) fn holds(item: &ClipboardItem, paths: &[String], moving: bool, token: &str) -> bool {
    let payload = |mime: &str| {
        item.entries().iter().find_map(|entry| match entry {
            ClipboardEntry::Mime(payload) => payload.get(mime),
            _ => None,
        })
    };
    if let Some((_, own)) = payload(FLEA)
        .and_then(|bytes| parse_flea(&bytes))
        .filter(|_| !token.is_empty())
    {
        return own == token;
    }
    // The order the backend reads them in: GNOME's own list first, then the plain file list and KDE's cut mark.
    if let Some((op, offered, _)) = payload(GNOME)
        .and_then(|bytes| parse_gnome(&bytes))
        .filter(|(_, offered, _)| !offered.is_empty())
    {
        return (op == "cut") == moving && offered == paths;
    }
    let offered: HashSet<PathBuf> = item
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(files) => Some(files.paths()),
            _ => None,
        })
        .flatten()
        .cloned()
        .collect();
    let read: HashSet<PathBuf> = paths.iter().map(bytename::exact).collect();
    let cut = payload(KDE_CUT).is_some_and(|bytes| parse_kde_cut(&bytes));
    !read.is_empty() && cut == moving && offered == read
}

// Sample input: "'/srv/it'\\''s here.txt'" is "/srv/it's here.txt", the form Copy As Quoted writes; an unpaired quote stays. Its $'...' form, for a name that is not UTF-8, is None where it is malformed or hides a control character.
fn unquote(line: &str) -> Option<String> {
    if let Some(body) = line
        .strip_prefix("$'")
        .and_then(|rest| rest.strip_suffix('\''))
    {
        let raw = unescaped(body).filter(|raw| !controls(raw))?;
        let os = bytename::os_from_bytes(&raw);
        return Some(bytename::path_text(Path::new(&os)).into_owned());
    }
    for quote in ['"', '\''] {
        if let Some(body) = line
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return Some(if quote == '\'' {
                body.replace("'\\''", "'")
            } else {
                body.to_owned()
            });
        }
    }
    Some(line.to_owned())
}

// Sample input: r"/d/it\'s\xff" is b"/d/it's\xff". Only the escapes Copy As Quoted writes are read, so any other one, or a bare quote, is None.
fn unescaped(body: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(body.len());
    let mut rest = body.bytes();
    while let Some(byte) = rest.next() {
        out.push(match byte {
            b'\'' => return None,
            b'\\' => match rest.next()? {
                kept @ (b'\'' | b'\\') => kept,
                b'x' => {
                    let mut digit = || char::from(rest.next()?).to_digit(16);
                    let high = digit()?;
                    (high << 4 | digit()?) as u8
                }
                _ => return None,
            },
            byte => byte,
        });
    }
    Some(out)
}

// Sample input: "https://a/b" and "mailto:gm@box" are ("https", _) and ("mailto", _); "Re: a.txt" and "./a:b" are file names.
fn scheme(line: &str) -> Option<(&str, &str)> {
    let (name, rest) = line.split_once(':')?;
    let mut letters = name.bytes();
    let named = letters.next().is_some_and(|b| b.is_ascii_alphabetic())
        && letters.all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
    (named && (rest.starts_with("//") || !line.contains(' '))).then_some((name, rest))
}

// Percent-decoded bytes, since a file name need not be UTF-8; a "%" with no two hex digits after it is itself.
fn decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let nibble = |at: usize| Some(char::from(*bytes.get(at)?).to_digit(16)? as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], nibble(at + 1), nibble(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high << 4 | low);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    out
}

fn controls(raw: &[u8]) -> bool {
    raw.utf8_chunks()
        .any(|chunk| chunk.valid().chars().any(char::is_control))
}

/// The absolute local path the text names, or None for several lines, a control character, another machine or scheme, or nothing.
pub(crate) fn target(text: &str, current: &str, home: &str) -> Option<String> {
    if text.len() > LONGEST {
        return None;
    }
    // Only the line's own end is dropped, since a name may begin or end with a space.
    let line = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    // Every check reads the line as written, before ".." can drop the part that fails it.
    if controls(line.as_bytes()) {
        return None;
    }
    let body = unquote(line)?;
    if let Some((name, rest)) = scheme(&body) {
        let rest = rest
            .strip_prefix("//")
            .filter(|_| name.eq_ignore_ascii_case("file"))?;
        let raw = decoded(super::local_part(rest)?);
        return (!controls(&raw)).then(|| {
            let os = bytename::os_from_bytes(&raw);
            let path = Path::new(&os);
            super::normalize(&bytename::path_text(path))
        });
    }
    if body.trim().is_empty() || super::is_network_uri(&body) {
        return None;
    }
    let path = super::absolute(&body, current, home);
    // Recent and the other listings that are no folder give a relative path nowhere to start.
    let rooted = body.starts_with('/') || super::homed(&body, home).is_some();
    (rooted || current.starts_with('/')).then_some(path)
}

#[cfg(test)]
#[path = "pasted_tests.rs"]
mod tests;
