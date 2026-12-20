use super::container::{Input, MAX_ART};
use super::zip_directory::{Directory, Entry};
use crate::backend::model3d::xml::{self, Document};
use std::io::{Read, Seek};
use std::path::Path;

const ODF_THUMB: &[u8] = b"Thumbnails/thumbnail.png";
const CREATOR: &[&[u8]] = &[b"mergedimage.png", b"preview.png", ODF_THUMB];
const OOXML: &[&[u8]] = &[
    b"docProps/thumbnail.jpeg",
    b"docProps/thumbnail.jpg",
    b"docProps/thumbnail.png",
];
const MAX_XML: usize = 512 * 1024;

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Kind {
    Automatic = 0,
    Creator = 1,
    Comic = 2,
    Epub = 3,
    Office = 4,
}

impl Kind {
    pub(super) fn for_path(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("kra" | "ora") => Self::Creator,
            Some("cbz") => Self::Comic,
            Some("epub") => Self::Epub,
            Some("odt" | "ods" | "odp" | "docx" | "xlsx" | "pptx") => Self::Office,
            _ => Self::Automatic,
        }
    }

    pub(super) fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::Automatic,
            1 => Self::Creator,
            2 => Self::Comic,
            3 => Self::Epub,
            4 => Self::Office,
            _ => return None,
        })
    }
}

pub(super) fn try_candidates<R: Read + Seek, T>(
    input: &mut Input<R>,
    kind: Kind,
    mut decode: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    let dir = Directory::read(input)?;
    if matches!(kind, Kind::Epub)
        || (matches!(kind, Kind::Automatic) && dir.get(b"META-INF/container.xml").is_some())
    {
        let entry = epub(input, &dir)?;
        return decode(&dir.open(input, entry, MAX_ART)?);
    }
    let mut try_entry = |entry: &Entry| decode(&dir.open(input, entry, MAX_ART)?);
    let by_name = |name: &&[u8]| dir.get(name);
    match kind {
        Kind::Creator => CREATOR.iter().filter_map(by_name).find_map(try_entry),
        Kind::Office => std::iter::once(&ODF_THUMB)
            .chain(OOXML)
            .filter_map(by_name)
            .find_map(try_entry),
        Kind::Comic => try_entry(comic(&dir, false)?),
        Kind::Automatic => CREATOR.iter()
            .chain(OOXML)
            .filter_map(by_name)
            .find_map(&mut try_entry)
            .or_else(|| try_entry(comic(&dir, true)?)),
        Kind::Epub => None,
    }
}

fn comic(dir: &Directory, skip_named: bool) -> Option<&Entry> {
    dir.entries.iter().filter(|entry| {
        let name = entry.name.as_slice();
        !(skip_named && (CREATOR.contains(&name) || OOXML.contains(&name)))
            && !name.contains(&b'\\')
            && name.split(|&b| b == b'/').all(|part| {
                !part.is_empty() && !part.starts_with(b".") && !part.eq_ignore_ascii_case(b"__MACOSX")
            })
            && name.iter().rposition(|&b| b == b'.').is_some_and(|dot| {
                [b"jpg".as_slice(), b"jpeg", b"png", b"webp"]
                    .iter()
                    .any(|candidate| name[dot + 1..].eq_ignore_ascii_case(candidate))
            })
    }).min_by(|a, b| crate::backend::sort::name_order(&a.name, &b.name))
}

fn xml_member<R: Read + Seek>(input: &mut Input<R>, dir: &Directory, path: &[u8]) -> Option<Document> {
    let bytes = dir.open(input, dir.get(path)?, MAX_XML)?;
    xml::parse(std::str::from_utf8(&bytes).ok()?).ok()
}

fn epub<'a, R: Read + Seek>(input: &mut Input<R>, dir: &'a Directory) -> Option<&'a Entry> {
    let container = xml_member(input, dir, b"META-INF/container.xml")?;
    let roots = container.child(container.root, "rootfiles")?;
    let root = container.child(roots, "rootfile")?;
    let opf_path = relative_path(&[], container.nodes[root].attr("full-path")?)?;
    let opf = xml_member(input, dir, &opf_path)?;
    let manifest = opf.child(opf.root, "manifest")?;
    let items = || opf.children(manifest, "item").map(|id| &opf.nodes[id]);
    let cover_id = opf.child(opf.root, "metadata").and_then(|metadata| {
        opf.children(metadata, "meta").find_map(|id| {
            let node = &opf.nodes[id];
            (node.attr("name")? == "cover").then(|| node.attr("content")).flatten()
        })
    });
    let item = items().find(|node| node.attr("properties").is_some_and(|props| {
        props.split_ascii_whitespace().any(|prop| prop == "cover-image")
    })).or_else(|| cover_id.and_then(|id| items().find(|node| node.attr("id") == Some(id))))
        .or_else(|| items().find(|node| node.attr("id") == Some("cover-image")))?;
    let base = opf_path.iter().rposition(|&byte| byte == b'/')
        .map_or(&[][..], |slash| &opf_path[..slash]);
    let path = relative_path(base, item.attr("href")?)?;
    dir.get(&path)
}

fn relative_path(base: &[u8], path: &str) -> Option<Vec<u8>> {
    let path = path.split_once('#').map_or(path, |(path, _)| path);
    let mut remaining = path.as_bytes();
    let mut decoded = Vec::with_capacity(path.len());
    while let Some((&byte, rest)) = remaining.split_first() {
        remaining = rest;
        if byte == b'%' {
            let (hex, tail) = rest.split_first_chunk::<2>()?;
            let high = char::from(hex[0]).to_digit(16)?;
            let low = char::from(hex[1]).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
            remaining = tail;
        } else {
            decoded.push(byte);
        }
    }
    let has_scheme = decoded.iter().position(|&byte| byte == b':').is_some_and(|colon| {
        decoded[..colon].first().is_some_and(u8::is_ascii_alphabetic)
            && decoded[1..colon].iter().all(|&byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
            })
    });
    if decoded.is_empty() || decoded.starts_with(b"/") || has_scheme
        || decoded.iter().any(|byte| matches!(byte, b'\\' | 0))
    {
        return None;
    }
    let mut parts: Vec<_> = base.split(|&byte| byte == b'/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in decoded.split(|&byte| byte == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join(&b'/'))
}

#[cfg(test)]
#[path = "zip_thumb_tests.rs"]
mod tests;
