// The arena keeps its shape: a UTF-8 row costs its name and one Span, a raw row adds its exact tail.
use super::*;
use crate::backend::listing::{Listing, Span};
use crate::backend::testdir::TestDir;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

// One offset, one length and two flags fit in eight bytes.
const SPAN_BYTES: usize = 8;

fn arena(l: &Listing) -> usize {
    l.names.len() + l.spans.len() * std::mem::size_of::<Span>()
}

#[test]
fn a_utf8_row_holds_its_name_and_an_eight_byte_span_and_a_raw_row_adds_its_exact_tail() {
    let d = TestDir::new("scan-exact-utf8");
    let utf8: Vec<String> = (0..500)
        .map(|i| format!("report_final_draft_{i:04}.txt"))
        .collect();
    for name in &utf8 {
        d.file(name, "");
    }
    let (l, _) = scan(d.path().to_str().unwrap(), false).unwrap();
    assert_eq!(
        l.names.len(),
        utf8.iter().map(String::len).sum::<usize>(),
        "a UTF-8 name is stored byte for byte"
    );
    assert_eq!(
        (std::mem::size_of::<Span>(), l.spans.len()),
        (SPAN_BYTES, utf8.len()),
        "one Span per file, at the 8 bytes the layout gives it"
    );

    let r = TestDir::new("scan-exact-raw");
    let raw: Vec<Vec<u8>> = (0..500)
        .map(|i| [format!("report_final_{i:04}").as_bytes(), b"\xff.txt"].concat())
        .collect();
    for name in &raw {
        std::fs::write(r.path().join(OsStr::from_bytes(name)), "").unwrap();
    }
    let (lr, _) = scan(r.path().to_str().unwrap(), false).unwrap();
    // The lossy spelling turns the one 0xff into three bytes; the tail is one NUL and two hex digits per raw byte.
    let lossy: usize = raw.iter().map(|name| name.len() + 2).sum();
    let tails: usize = raw.iter().map(|name| 1 + 2 * name.len()).sum();
    assert_eq!(
        lr.names.len(),
        lossy + tails,
        "a raw name costs its lossy spelling and its exact tail"
    );
    assert_eq!(lr.spans.len(), raw.len(), "a raw file still holds one Span");
    for i in 0..lr.len() {
        let exact = flea::bytename::text_path(lr.name(i));
        assert!(
            raw.iter()
                .any(|name| exact.as_os_str().as_bytes() == name.as_slice()),
            "row {i} names its own bytes"
        );
    }
    eprintln!(
        "ARENA bytes per row: utf8 {:.1} (names {:.1} + span {}), raw {:.1} (names {:.1}, lossy only {:.1})",
        arena(&l) as f64 / l.len() as f64,
        l.names.len() as f64 / l.len() as f64,
        std::mem::size_of::<Span>(),
        arena(&lr) as f64 / lr.len() as f64,
        lr.names.len() as f64 / lr.len() as f64,
        lossy as f64 / lr.len() as f64,
    );
}

// A short read returns the arena and span capacity it did not use.
#[test]
fn a_finished_listing_holds_no_capacity_past_its_rows() {
    let d = TestDir::new("scan-trim");
    for i in 0..40 {
        d.file(&format!("kept-{i}.txt"), "");
    }
    d.file("café.txt", "");
    let (l, _) = scan(d.path().to_str().unwrap(), false).unwrap();
    // readdir order, so the names are checked as a set and not by row.
    let mut names: Vec<&str> = (0..l.len()).map(|row| l.name(row)).collect();
    names.sort_unstable();
    assert_eq!(names.len(), 41);
    assert!(names.contains(&"café.txt"), "{names:?}");
    assert_eq!(
        l.names.len(),
        (0..40)
            .map(|i| format!("kept-{i}.txt").len())
            .sum::<usize>()
            + "café.txt".len(),
        "the trim keeps every byte it still indexes"
    );
    assert_eq!(l.names.capacity(), l.names.len(), "names keep no slack");
    assert_eq!(l.spans.capacity(), l.spans.len(), "spans keep no slack");
}

#[test]
fn multiple_getdents_batches_keep_exact_names_types_and_hidden_rules() {
    use std::collections::BTreeMap;
    use std::os::unix::fs::{symlink, MetadataExt};

    let d = TestDir::new("scan-multiple-buffers");
    let folder = d.dir("listing");
    let suffix = "x".repeat(160);
    let mut expected: BTreeMap<Vec<u8>, (bool, bool)> = BTreeMap::new();
    // The filename bytes alone exceed one 128 KiB dirent buffer.
    for i in 0..900 {
        let name = format!("entry-{i:04}-{suffix}");
        std::fs::File::create(folder.join(&name)).unwrap();
        expected.insert(name.into_bytes(), (false, false));
    }
    std::fs::File::create(folder.join(OsStr::from_bytes(b"raw-\xff"))).unwrap();
    expected.insert(b"raw-\xff".to_vec(), (false, false));
    d.dir("listing/sub");
    expected.insert(b"sub".to_vec(), (true, false));
    symlink("sub", folder.join("link")).unwrap();
    expected.insert(b"link".to_vec(), (false, true));

    std::fs::File::create(folder.join(OsStr::from_bytes(b"hidden-\xfe"))).unwrap();
    d.file("listing/.ordinary-dotfile", "");
    std::fs::write(folder.join(".hidden"), b"hidden-\xfe\n").unwrap();

    for hidden in [false, true] {
        if hidden {
            for name in [b".hidden".as_slice(), b".ordinary-dotfile", b"hidden-\xfe"] {
                expected.insert(name.to_vec(), (false, false));
            }
        }
        let (l, _) = scan(folder.to_str().unwrap(), hidden).unwrap();
        let actual = (0..l.len())
            .map(|i| {
                let name = flea::bytename::text_name(l.name(i)).as_bytes().to_vec();
                (name, (l.is_dir(i), l.spans[i].is_symlink()))
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(l.len(), expected.len());
        assert_eq!(actual, expected);
        let metadata = std::fs::metadata(&folder).unwrap();
        assert_eq!(
            (l.base_dev, l.base_ino),
            (metadata.dev(), Some(metadata.ino()))
        );
    }
}
