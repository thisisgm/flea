use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::thumbwrite;
use std::path::Path;

#[test]
fn a_uri_is_percent_encoded_and_absolute() {
    assert_eq!(uri_for(Path::new("/tmp/a.jpg")), "file:///tmp/a.jpg");
    assert_eq!(
        uri_for(Path::new("/tmp/two words.jpg")),
        "file:///tmp/two%20words.jpg"
    );
    assert_eq!(
        uri_for(Path::new("/tmp/a;b#c?d.jpg")),
        "file:///tmp/a%3Bb%23c%3Fd.jpg"
    );
    // A slash separating components is structure and is never encoded.
    assert_eq!(uri_for(Path::new("/a/b/c.jpg")), "file:///a/b/c.jpg");
    assert_eq!(uri_for(Path::new("/tmp/~a.jpg")), "file:///tmp/~a.jpg");
    // A non-ASCII name is escaped one UTF-8 byte at a time, which is what GLib does.
    assert_eq!(
        uri_for(Path::new("/tmp/caf\u{e9}.jpg")),
        "file:///tmp/caf%C3%A9.jpg"
    );
    // A name that is not UTF-8 is escaped from its own bytes, never from a lossy or exact spelling.
    let raw = std::ffi::OsStr::from_bytes(b"/tmp/a\xff.jpg");
    assert_eq!(uri_for(Path::new(raw)), "file:///tmp/a%FF.jpg");
}

#[test]
fn a_uri_matches_the_one_gnome_wrote_for_a_real_entry() {
    // GNOME leaves "@" and "(" literal, so an RFC 3986 unreserved set misses this entry outright.
    let p = Path::new("/home/gm/Downloads/CleanShot 2026-08-17 at 18.25.25@2x.png");
    let uri = uri_for(p);
    assert_eq!(
        uri,
        "file:///home/gm/Downloads/CleanShot%202026-08-17%20at%2018.25.25@2x.png"
    );
    assert_eq!(
        Cache::new()
            .large_path(&uri)
            .file_name()
            .unwrap()
            .to_string_lossy(),
        "67471ae1929105f9f387addc0af2eb20.png"
    );
    assert_eq!(
        uri_for(Path::new("/tmp/a (1).jpg")),
        "file:///tmp/a%20(1).jpg"
    );
}

#[test]
fn the_cache_filename_is_the_md5_of_the_uri() {
    let c = Cache::new();
    let uri = "file:///home/gm/Videos/screen-recording-2020-01-02_03-04-05.mp4";
    let p = c.large_path(uri);
    assert_eq!(
        p.file_name().unwrap().to_string_lossy(),
        "4b971187c53a6a6ff1925d1147d8dacf.png"
    );
    assert!(p
        .to_string_lossy()
        .ends_with("/thumbnails/large/4b971187c53a6a6ff1925d1147d8dacf.png"));
}

#[test]
fn the_fail_path_is_namespaced_by_this_application() {
    let c = Cache::new();
    let p = c.fail_path("file:///tmp/a.jpg");
    assert!(p.to_string_lossy().contains("/thumbnails/fail/flea/"));
    assert!(p.to_string_lossy().ends_with(".png"));
}

#[test]
fn a_cache_can_be_rooted_at_a_given_directory() {
    let c = Cache::at(PathBuf::from("/x/y/thumbnails"));
    assert_eq!(
        c.large_path("file:///tmp/a.jpg").parent().unwrap(),
        Path::new("/x/y/thumbnails/large")
    );
    assert_eq!(
        c.fail_path("file:///tmp/a.jpg").parent().unwrap(),
        Path::new("/x/y/thumbnails/fail/flea")
    );
    assert!(default_root().ends_with("thumbnails"));
}

#[test]
fn a_text_chunk_is_read_by_key() {
    // A minimal PNG: signature, then one tEXt chunk holding "Thumb::MTime\x00123".
    let mut png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let payload = b"Thumb::MTime\x00123";
    png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    png.extend_from_slice(b"tEXt");
    png.extend_from_slice(payload);
    png.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(png_text(&png, "Thumb::MTime"), Some("123".to_string()));
    assert_eq!(png_text(&png, "Thumb::URI"), None);
}

#[test]
fn a_text_chunk_behind_an_earlier_chunk_is_still_found() {
    // The walk must step over a whole chunk, so the tEXt here sits behind a real 13-byte IHDR.
    let mut png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let ihdr = [0u8; 13];
    png.extend_from_slice(&(ihdr.len() as u32).to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&ihdr);
    png.extend_from_slice(&[0, 0, 0, 0]);
    let payload = b"Thumb::MTime\x00123";
    png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    png.extend_from_slice(b"tEXt");
    png.extend_from_slice(payload);
    png.extend_from_slice(&[0, 0, 0, 0]);
    assert_eq!(png_text(&png, "Thumb::MTime"), Some("123".to_string()));
}

#[test]
fn a_truncated_png_is_none_not_a_panic() {
    assert_eq!(png_text(&[], "Thumb::MTime"), None);
    assert_eq!(png_text(&[0x89, b'P', b'N', b'G'], "Thumb::MTime"), None);
    let mut png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend_from_slice(&(9999u32).to_be_bytes());
    png.extend_from_slice(b"tEXt");
    png.extend_from_slice(b"short");
    assert_eq!(png_text(&png, "Thumb::MTime"), None);
}

#[test]
fn a_missing_entry_is_a_miss() {
    let c = Cache::new();
    assert!(matches!(
        c.lookup(Path::new("/definitely/not/here.jpg"), 0, TABLE),
        Hit::Miss
    ));
}

const FIXTURE_SRC: &str = "/home/gm/fixture (1).jpg";

// A PNG carrying one tEXt chunk, hand assembled because this module has no chunk writer yet.
fn stamped_png(mtime: i64) -> Vec<u8> {
    let payload = format!("Thumb::MTime\0{}", mtime).into_bytes();
    let mut png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    png.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    png.extend_from_slice(b"tEXt");
    png.extend_from_slice(&payload);
    png.extend_from_slice(&[0, 0, 0, 0]);
    png
}

// The table every fixture marker is written under and looked up with, unless a test names another.
const TABLE: &str = "table-a";

// A real fail marker for FIXTURE_SRC, written through the production writer; None leaves the table key out, the shape before this key existed.
fn marker(c: &Cache, mtime: i64, table: Option<&str>) {
    let uri = uri_for(Path::new(FIXTURE_SRC));
    let entry = c.fail_path(&uri);
    std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
    thumbwrite::write_marker(&entry, &uri, mtime, table).unwrap();
}

fn lookup_fixture(
    tag: &str,
    fail_at: Option<i64>,
    large_at: Option<i64>,
    ask: i64,
) -> (TestDir, Hit) {
    let root = TestDir::new(tag);
    let c = Cache::at(root.path().to_path_buf());
    if let Some(mtime) = fail_at {
        marker(&c, mtime, Some(TABLE));
    }
    if let Some(mtime) = large_at {
        let entry = c.large_path(&uri_for(Path::new(FIXTURE_SRC)));
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, stamped_png(mtime)).unwrap();
    }
    (root, c.lookup(Path::new(FIXTURE_SRC), ask, TABLE))
}

#[test]
fn a_recorded_failure_wins_over_a_present_thumbnail() {
    let (_root, hit) = lookup_fixture("thumbcache-order", Some(7), Some(7), 7);
    assert!(matches!(hit, Hit::Failed));
}

#[test]
fn a_thumbnail_stamped_with_another_mtime_is_a_miss() {
    let (_root, hit) = lookup_fixture("thumbcache-stale", None, Some(7), 8);
    assert!(matches!(hit, Hit::Miss));
}

#[test]
fn a_matching_thumbnail_is_ready_and_names_its_file() {
    let (root, hit) = lookup_fixture("thumbcache-ready", None, Some(7), 7);
    let want = Cache::at(root.path().to_path_buf()).large_path(&uri_for(Path::new(FIXTURE_SRC)));
    let got = match hit {
        Hit::Ready(p) => Some(p),
        _ => None,
    };
    assert_eq!(got, Some(want));
}

#[test]
fn a_marker_counts_only_for_the_table_that_made_it() {
    let root = TestDir::new("thumbcache-table");
    let c = Cache::at(root.path().to_path_buf());
    marker(&c, 7, Some("table-a"));
    let src = Path::new(FIXTURE_SRC);
    assert!(matches!(c.lookup(src, 7, "table-a"), Hit::Failed));
    assert!(matches!(c.lookup(src, 7, "table-b"), Hit::Miss));
    assert!(
        matches!(c.lookup(src, 8, "table-a"), Hit::Miss),
        "the table matching does not excuse another mtime"
    );
}

#[test]
fn a_marker_with_no_table_key_is_a_miss() {
    let root = TestDir::new("thumbcache-legacy");
    let c = Cache::at(root.path().to_path_buf());
    marker(&c, 7, None);
    assert!(matches!(
        c.lookup(Path::new(FIXTURE_SRC), 7, "table-a"),
        Hit::Miss
    ));
}

fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut chunk = (payload.len() as u32).to_be_bytes().to_vec();
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(payload);
    chunk.extend_from_slice(&[0; CHUNK_CRC_BYTES]);
    chunk
}

fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
    [&PNG_SIGNATURE[..], &chunks.concat()].concat()
}

#[test]
fn a_bounded_read_answers_what_the_whole_file_answers() {
    let stamp = chunk(b"tEXt", b"Thumb::MTime\x007");
    let foreign = |size: usize| chunk(b"tEXt", &[b"Comment\0".to_vec(), vec![b'x'; size]].concat());
    let image = chunk(b"IDAT", &vec![0; HEAD_BYTES * 3]);
    let straddling = HEAD_BYTES - PNG_SIGNATURE.len() - 2 * CHUNK_HEADER_BYTES - 20;
    let mut cases = vec![
        png(&[stamp.clone(), image.clone()]),
        png(&[foreign(HEAD_BYTES * 2), stamp.clone(), image.clone()]),
        png(&[foreign(straddling), stamp.clone(), image.clone()]),
        png(&[image.clone(), stamp.clone()]),
        png(&[chunk(b"tEXt", b"Thumb::MTime\0\xff"), image.clone()]),
        png(std::slice::from_ref(&stamp)),
        vec![b'x'; HEAD_BYTES * 2],
        Vec::new(),
    ];
    let mut cut = png(&[foreign(HEAD_BYTES * 2), stamp.clone()]);
    cut.truncate(HEAD_BYTES + 100);
    cases.push(cut);
    let root = TestDir::new("thumbcache-head");
    for (at, bytes) in cases.iter().enumerate() {
        let file = root.join("entry.png");
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(
            entry_texts(&file, [MTIME_KEY, TABLE_KEY]),
            Some([MTIME_KEY, TABLE_KEY].map(|key| png_text(bytes, key))),
            "case {at}"
        );
    }
    assert_eq!(entry_texts(&root.join("absent.png"), [MTIME_KEY]), None);
}

#[test]
fn a_stamp_ahead_of_the_image_is_found_in_the_head_alone() {
    let stamp = chunk(b"tEXt", b"Thumb::MTime\x007");
    let image = chunk(b"IDAT", &vec![0; HEAD_BYTES * 3]);
    let head = |chunks: &[Vec<u8>]| find_text(&png(chunks)[..HEAD_BYTES], MTIME_KEY);
    assert_eq!(head(&[stamp, image.clone()]), Text::Found("7".into()));
    assert_eq!(head(std::slice::from_ref(&image)), Text::Absent);
    let long = chunk(b"zTXt", &vec![0; HEAD_BYTES]);
    assert_eq!(head(&[long, image]), Text::Cut);
}

#[test]
fn split_keys_across_head_boundary_both_survive_full_read() {
    let mtime = chunk(b"tEXt", format!("{MTIME_KEY}\07").as_bytes());
    let table = chunk(b"tEXt", format!("{TABLE_KEY}\0table-a").as_bytes());
    let pad = chunk(
        b"tEXt",
        &[b"Comment\0".to_vec(), vec![b'x'; HEAD_BYTES]].concat(),
    );
    let image = chunk(b"IDAT", &[0; 64]);
    let root = TestDir::new("thumbcache-split-keys");
    let c = Cache::at(root.path().to_path_buf());
    let src = Path::new(FIXTURE_SRC);
    let fail = c.fail_path(&uri_for(src));
    std::fs::create_dir_all(fail.parent().unwrap()).unwrap();

    for (label, bytes) in [
        (
            "mtime-in-head",
            png(&[mtime.clone(), pad.clone(), table.clone(), image.clone()]),
        ),
        ("table-in-head", png(&[table, pad, mtime, image])),
    ] {
        std::fs::write(&fail, &bytes).unwrap();
        assert_eq!(
            entry_texts(&fail, [MTIME_KEY, TABLE_KEY]),
            Some([Some("7".into()), Some("table-a".into())]),
            "{label}: both keys must survive full-file read"
        );
        assert!(
            matches!(c.lookup(src, 7, "table-a"), Hit::Failed),
            "{label}: valid split-key failure marker must not be retried"
        );
    }
}

#[test]
fn the_uri_literal_table_matches_escaping_for_every_byte() {
    let path: Vec<u8> = (0..=255).collect();
    let expected = path.iter().fold(String::from("file://"), |mut out, &b| {
        if b.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(&b) {
            out.push(char::from(b));
        } else {
            use std::fmt::Write;
            write!(out, "%{b:02X}").unwrap();
        }
        out
    });
    assert_eq!(
        uri_for(Path::new(std::ffi::OsStr::from_bytes(&path))),
        expected
    );
}
