use super::container::{sniff, Input, MAX_ART};
use super::zip_directory::{Directory, Entry};
use crate::backend::model3d::xml::{self, Document};
use std::io::{Read, Seek};
use std::path::Path;

const CREATOR: &[&[u8]] = &[b"mergedimage.png", b"preview.png", b"Thumbnails/thumbnail.png"];
const OFFICE: &[&[u8]] = &[
    b"Thumbnails/thumbnail.png",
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

pub(super) fn extract<R: Read + Seek>(input: &mut Input<R>, kind: Kind) -> Option<Vec<u8>> {
    let dir = Directory::read(input)?;
    match kind {
        Kind::Creator => named(input, &dir, CREATOR),
        Kind::Office => named(input, &dir, OFFICE),
        Kind::Epub => epub(input, &dir),
        Kind::Comic => image(input, &dir, comic(&dir)?),
        Kind::Automatic if dir.get(b"META-INF/container.xml").is_some() => epub(input, &dir),
        Kind::Automatic => named(input, &dir, CREATOR)
            .or_else(|| named(input, &dir, OFFICE))
            .or_else(|| image(input, &dir, comic(&dir)?)),
    }
}

fn image<R: Read + Seek>(input: &mut Input<R>, dir: &Directory, entry: &Entry) -> Option<Vec<u8>> {
    let bytes = dir.open(input, entry, MAX_ART)?;
    sniff(&bytes)?;
    Some(bytes)
}

fn named<R: Read + Seek>(input: &mut Input<R>, dir: &Directory, names: &[&[u8]]) -> Option<Vec<u8>> {
    names.iter().find_map(|name| image(input, dir, dir.get(name)?))
}

fn comic(dir: &Directory) -> Option<&Entry> {
    dir.entries.iter().filter(|entry| {
        let name = &entry.name;
        !name.contains(&b'\\')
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

fn epub<R: Read + Seek>(input: &mut Input<R>, dir: &Directory) -> Option<Vec<u8>> {
    let container = xml_member(input, dir, b"META-INF/container.xml")?;
    let roots = container.child(container.root, "rootfiles")?;
    let root = container.child(roots, "rootfile")?;
    let opf_path = relative_path(container.nodes[root].attr("full-path")?)?;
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
    let href = relative_path(item.attr("href")?)?;
    let path = match opf_path.iter().rposition(|&byte| byte == b'/') {
        Some(slash) => [&opf_path[..=slash], &href].concat(),
        None => href,
    };
    image(input, dir, dir.get(&path)?)
}

fn relative_path(path: &str) -> Option<Vec<u8>> {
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
    if decoded.iter().any(|byte| matches!(byte, b'\\' | b':' | b'?' | 0))
        || decoded.split(|&byte| byte == b'/').any(|part| part.is_empty() || part == b"..")
    {
        return None;
    }
    let path = decoded.split(|&byte| byte == b'/')
        .filter(|&part| part != b".")
        .collect::<Vec<_>>()
        .join(&b'/');
    (!path.is_empty()).then_some(path)
}

#[cfg(test)]
#[path = "zip_thumb_tests.rs"]
mod tests;
