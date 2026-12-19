use super::*;
use flea::inflate::crc32;
use std::io::Cursor;

const PNG: &[u8] = b"\x89PNGcover";
const JPEG: &[u8] = b"\xff\xd8cover";
const WEBP: &[u8] = b"RIFF\0\0\0\0WEBPcover";

fn zip(members: &[(&str, &[u8], bool)], zip64: bool) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut central = Vec::new();
    for &(name, data, deflate) in members {
        let offset = bytes.len() as u32;
        let crc = crc32(data);
        let method = if deflate { 8u16 } else { 0 };
        let payload = if deflate {
            let len = data.len() as u16;
            [&[1], len.to_le_bytes().as_slice(), &(!len).to_le_bytes(), data].concat()
        } else {
            data.to_vec()
        };
        let packed = payload.len() as u32;
        let expanded = data.len() as u32;
        let name_len = name.len() as u16;
        bytes.extend_from_slice(b"PK\x03\x04");
        bytes.extend_from_slice(&[20, 0, 0, 0]);
        bytes.extend_from_slice(&method.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&crc.to_le_bytes());
        bytes.extend_from_slice(&packed.to_le_bytes());
        bytes.extend_from_slice(&expanded.to_le_bytes());
        bytes.extend_from_slice(&name_len.to_le_bytes());
        bytes.extend_from_slice(&[0; 2]);
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&payload);

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        let (packed_field, expanded_field, offset_field, extra) = if zip64 {
            (u32::MAX, u32::MAX, u32::MAX, 28u16)
        } else {
            (packed, expanded, offset, 0)
        };
        central.extend_from_slice(&packed_field.to_le_bytes());
        central.extend_from_slice(&expanded_field.to_le_bytes());
        central.extend_from_slice(&name_len.to_le_bytes());
        central.extend_from_slice(&extra.to_le_bytes());
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset_field.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
        if zip64 {
            central.extend_from_slice(&[1, 0, 24, 0]);
            for n in [expanded, packed, offset] {
                central.extend_from_slice(&u64::from(n).to_le_bytes());
            }
        }
    }
    let start = bytes.len() as u32;
    let size = central.len() as u32;
    let count = members.len() as u16;
    bytes.extend_from_slice(&central);
    if zip64 {
        let offset = bytes.len() as u64;
        bytes.extend_from_slice(b"PK\x06\x06");
        bytes.extend_from_slice(&44u64.to_le_bytes());
        bytes.extend_from_slice(&[45, 0, 45, 0]);
        bytes.extend_from_slice(&[0; 8]);
        for value in [u64::from(count), u64::from(count), u64::from(size), u64::from(start)] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(b"PK\x06\x07");
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
    }
    bytes.extend_from_slice(b"PK\x05\x06");
    bytes.extend_from_slice(&[0; 4]);
    let (count, size, start) = if zip64 { (u16::MAX, u32::MAX, u32::MAX) } else { (count, size, start) };
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&[0; 2]);
    bytes
}

fn cover(bytes: &[u8], kind: Kind) -> Option<Vec<u8>> {
    extract(&mut Input::new(Cursor::new(bytes)).unwrap(), kind)
}

#[test]
fn kra_prefers_merged_image_and_docx_prefers_declared_thumbnail_names() {
    let kra = zip(&[("preview.png", WEBP, false), ("mergedimage.png", PNG, true)], false);
    let docx = zip(&[("docProps/thumbnail.jpg", PNG, false), ("docProps/thumbnail.jpeg", JPEG, false)], true);
    assert_eq!(cover(&kra, Kind::Creator).as_deref(), Some(PNG));
    assert_eq!(cover(&docx, Kind::Office).as_deref(), Some(JPEG));
}

#[test]
fn cbz_natural_order_skips_metadata_and_hidden_images() {
    let bytes = zip(&[
        ("chapter/10.jpg", JPEG, false),
        ("chapter/2.png", PNG, false),
        ("chapter/.hidden/1.webp", WEBP, false),
        ("__MACOSX/0.jpg", JPEG, false),
        ("docProps/thumbnail.jpeg", JPEG, false),
    ], false);
    assert_eq!(cover(&bytes, Kind::Comic).as_deref(), Some(PNG));
}

#[test]
fn epub_resolves_relative_cover_by_property_meta_or_id() {
    let container = br#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
    let path = "OPS/img/front cover.jpg";
    for (metadata, attrs) in [
        ("", r#"id="art" properties="other cover-image""#),
        (r#"<metadata><meta name="cover" content="art"/></metadata>"#, r#"id="art""#),
        ("", r#"id="cover-image""#),
    ] {
        let opf = format!(r#"<package>{metadata}<manifest><item href="img/front%20cover.jpg" {attrs}/></manifest></package>"#);
        let bytes = zip(&[("META-INF/container.xml", container, true), ("OPS/book.opf", opf.as_bytes(), false), (path, JPEG, false)], false);
        assert_eq!(cover(&bytes, Kind::Epub).as_deref(), Some(JPEG));
    }
    let opf = br#"<package><manifest><item id="cover-image" href="%2e%2e/cover.jpg"/></manifest></package>"#;
    let bytes = zip(&[("META-INF/container.xml", container, false), ("OPS/book.opf", opf, false), ("cover.jpg", JPEG, false)], false);
    assert!(cover(&bytes, Kind::Epub).is_none());
}

#[test]
fn rejects_expansion_bomb_and_deflate_past_declared_output() {
    let mut bytes = zip(&[("mergedimage.png", PNG, true)], false);
    let central = bytes.windows(4).position(|part| part == b"PK\x01\x02").unwrap();
    for declared in [MAX_ART as u32 + 1, PNG.len() as u32 - 1] {
        bytes[central + 24..central + 28].copy_from_slice(&declared.to_le_bytes());
        assert!(cover(&bytes, Kind::Creator).is_none());
    }
}
