use super::*;
use crate::backend::imgthumb::container::sniff;
use crate::backend::imgthumb::worker_tests::{finish_test_worker, send_job, spawn_test_worker};
use crate::backend::imgthumb::{landlock_abi, Codecs, ImageFormat};
use crate::backend::testdir::TestDir;
use crate::backend::workerlink::Heard;
use flea::forkjail::{NO_CODEC, SUCCEEDED};
use flea::inflate::crc32;
use std::io::Cursor;
use std::time::Duration;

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
            [
                &[1],
                len.to_le_bytes().as_slice(),
                &(!len).to_le_bytes(),
                data,
            ]
            .concat()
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
        for value in [
            u64::from(count),
            u64::from(count),
            u64::from(size),
            u64::from(start),
        ] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(b"PK\x06\x07");
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(&1u32.to_le_bytes());
    }
    bytes.extend_from_slice(b"PK\x05\x06");
    bytes.extend_from_slice(&[0; 4]);
    let (count, size, start) = if zip64 {
        (u16::MAX, u32::MAX, u32::MAX)
    } else {
        (count, size, start)
    };
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&start.to_le_bytes());
    bytes.extend_from_slice(&[0; 2]);
    bytes
}

fn cover(bytes: &[u8], kind: Kind) -> Option<Vec<u8>> {
    try_candidates(
        &mut Input::new(Cursor::new(bytes)).unwrap(),
        kind,
        |bytes| {
            sniff(bytes)?;
            Some(bytes.to_vec())
        },
    )
}

#[test]
fn kra_prefers_merged_image_and_docx_prefers_declared_thumbnail_names() {
    let kra = zip(
        &[("preview.png", WEBP, false), ("mergedimage.png", PNG, true)],
        false,
    );
    let docx = zip(
        &[
            ("docProps/thumbnail.jpg", PNG, false),
            ("docProps/thumbnail.jpeg", JPEG, false),
        ],
        true,
    );
    assert_eq!(cover(&kra, Kind::Creator).as_deref(), Some(PNG));
    assert_eq!(cover(&docx, Kind::Office).as_deref(), Some(JPEG));
}

#[test]
fn cbz_natural_order_skips_metadata_and_hidden_images() {
    let bytes = zip(
        &[
            ("chapter/10.jpg", JPEG, false),
            ("chapter/2.png", PNG, false),
            ("chapter/.hidden/1.webp", WEBP, false),
            ("__MACOSX/0.jpg", JPEG, false),
            ("docProps/thumbnail.jpeg", JPEG, false),
        ],
        false,
    );
    assert_eq!(cover(&bytes, Kind::Comic).as_deref(), Some(PNG));
}

#[test]
fn epub_resolves_relative_cover_by_property_meta_or_id() {
    let container =
        br#"<container><rootfiles><rootfile full-path="OPS/book.opf"/></rootfiles></container>"#;
    let path = "OPS/img/front cover.jpg";
    for (metadata, attrs) in [
        ("", r#"id="art" properties="other cover-image""#),
        (
            r#"<metadata><meta name="cover" content="art"/></metadata>"#,
            r#"id="art""#,
        ),
        ("", r#"id="cover-image""#),
    ] {
        let opf = format!(
            r#"<package>{metadata}<manifest><item href="img/front%20cover.jpg" {attrs}/></manifest></package>"#
        );
        let bytes = zip(
            &[
                ("META-INF/container.xml", container, true),
                ("OPS/book.opf", opf.as_bytes(), false),
                (path, JPEG, false),
            ],
            false,
        );
        assert_eq!(cover(&bytes, Kind::Epub).as_deref(), Some(JPEG));
    }
}

#[test]
fn epub_resolves_parent_segments_inside_the_archive() {
    for (package, href, member, expected) in [
        ("OPS/book.opf", "../cover.jpg", "cover.jpg", Some(JPEG)),
        (
            "OEBPS/text/content.opf",
            "../images/cover.png",
            "OEBPS/images/cover.png",
            Some(PNG),
        ),
        (
            "OPS/book.opf",
            "%2e%2e/./cover.jpg",
            "cover.jpg",
            Some(JPEG),
        ),
        ("OPS/book.opf", "../../etc/passwd", "etc/passwd", None),
        ("OPS/book.opf", "%2fcover.jpg", "cover.jpg", None),
    ] {
        let art = if member.ends_with(".png") { PNG } else { JPEG };
        let container = format!(
            r#"<container><rootfiles><rootfile full-path="{package}"/></rootfiles></container>"#
        );
        let opf = format!(
            r#"<package><manifest><item id="cover-image" href="{href}"/></manifest></package>"#
        );
        let bytes = zip(
            &[
                ("META-INF/container.xml", container.as_bytes(), false),
                (package, opf.as_bytes(), false),
                (member, art, false),
            ],
            false,
        );
        assert_eq!(cover(&bytes, Kind::Epub).as_deref(), expected, "{href}");
    }
}

#[test]
fn automatic_tries_named_members_only_once_before_the_first_comic_page() {
    let bytes = zip(
        &[
            ("Thumbnails/thumbnail.png", PNG, true),
            ("z.jpg", JPEG, false),
        ],
        false,
    );
    let mut rejected = Vec::new();
    let picked = try_candidates(
        &mut Input::new(Cursor::new(&bytes)).unwrap(),
        Kind::Automatic,
        |bytes| {
            if bytes == JPEG {
                return Some(bytes.to_vec());
            }
            rejected.push(bytes.to_vec());
            None
        },
    );
    assert_eq!(rejected, [PNG.to_vec()]);
    assert_eq!(picked.as_deref(), Some(JPEG));
}

#[test]
fn creator_worker_uses_the_first_decodable_image_within_the_pixel_cap() {
    let Some(abi) = landlock_abi() else {
        return;
    };
    let codecs = Codecs::load().expect("image codecs");
    let oversized = codecs
        .png
        .encode(&vec![0; 5000 * 5000 * 3], 5000, 5000, 3)
        .unwrap();
    let preferred = codecs
        .png
        .encode(&[40, 50, 60].repeat(128 * 128), 128, 128, 3)
        .unwrap();
    let preview = codecs
        .png
        .encode(&[70, 80, 90].repeat(256 * 256), 256, 256, 3)
        .unwrap();
    let corrupt = &preferred[..33];
    let dir = TestDir::new("tier2-creator-fallback");
    // Build all archives before spawning so slow CI CPUs never idle-exit the worker between writes.
    let jobs: Vec<_> = [
        (
            "large.kra",
            oversized.as_slice(),
            "preview.png",
            (256, [70, 80, 90]),
        ),
        (
            "large.ora",
            oversized.as_slice(),
            "Thumbnails/thumbnail.png",
            (256, [70, 80, 90]),
        ),
        ("corrupt.kra", corrupt, "preview.png", (256, [70, 80, 90])),
        (
            "preferred.kra",
            preferred.as_slice(),
            "preview.png",
            (128, [40, 50, 60]),
        ),
    ]
    .into_iter()
    .map(|(name, merged, preview_name, expected)| {
        let input = dir.join(name);
        let output = dir.file(&format!("{name}.png"), "");
        std::fs::write(
            &input,
            zip(
                &[
                    ("mergedimage.png", merged, false),
                    (preview_name, &preview, false),
                ],
                false,
            ),
        )
        .unwrap();
        (name, input, output, expected)
    })
    .collect();
    let (pid, socket) = spawn_test_worker(codecs, abi, Duration::from_secs(30));
    for (name, input, output, expected) in jobs {
        let size = 256 | (u32::from(Kind::for_path(&input) as u8) << 24);
        let reply = send_job(
            &socket,
            &input,
            &output,
            size,
            ImageFormat::ZipThumb.as_byte(),
        );
        assert!(
            matches!(reply, Heard::Byte(SUCCEEDED)),
            "{name}: heard={reply:?}"
        );
        let png = codecs.png.decode(&std::fs::read(output).unwrap()).unwrap();
        assert_eq!((png.width, png.height), (expected.0, expected.0));
        assert_eq!(&png.pixels[..3], &expected.1);
    }
    finish_test_worker(socket, pid);
}

#[test]
fn creator_worker_prefers_a_decoded_preview_to_a_missing_codec() {
    let Some(abi) = landlock_abi() else {
        return;
    };
    let mut codecs = Codecs::load().expect("image codecs");
    codecs.jpeg = None;
    let jpeg = include_bytes!("../../../crates/flea-gui/tests/fixtures/ey545-image-jpg.jpg");
    let png = codecs.png.encode(&[30, 40, 50], 1, 1, 3).unwrap();
    let dir = TestDir::new("tier2-creator-missing-codec");
    let jobs: Vec<_> = [
        ("good.kra", png.as_slice(), SUCCEEDED),
        ("bad.kra", PNG, NO_CODEC),
    ]
    .into_iter()
    .map(|(name, preview, expected)| {
        let input = dir.join(name);
        let output = dir.file(&format!("{name}.png"), "");
        std::fs::write(
            &input,
            zip(
                &[
                    ("mergedimage.png", jpeg, false),
                    ("preview.png", preview, false),
                ],
                false,
            ),
        )
        .unwrap();
        (name, input, output, expected)
    })
    .collect();
    let (pid, socket) = spawn_test_worker(codecs, abi, Duration::from_secs(30));
    for (name, input, output, expected) in jobs {
        let size = 256 | ((Kind::Creator as u32) << 24);
        let reply = send_job(
            &socket,
            &input,
            &output,
            size,
            ImageFormat::ZipThumb.as_byte(),
        );
        assert!(
            matches!(reply, Heard::Byte(byte) if byte == expected),
            "{name}: heard={reply:?}"
        );
    }
    finish_test_worker(socket, pid);
}

#[test]
fn rejects_expansion_bomb_and_deflate_past_declared_output() {
    let mut bytes = zip(&[("mergedimage.png", PNG, true)], false);
    let central = bytes
        .windows(4)
        .position(|part| part == b"PK\x01\x02")
        .unwrap();
    for declared in [MAX_ART as u32 + 1, PNG.len() as u32 - 1] {
        bytes[central + 24..central + 28].copy_from_slice(&declared.to_le_bytes());
        assert!(cover(&bytes, Kind::Creator).is_none());
    }
}
