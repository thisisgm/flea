use super::*;

#[test]
fn a_span_is_eight_bytes_with_both_flags() {
    assert_eq!(std::mem::size_of::<Span>(), 8);
}

#[test]
fn oversized_ascii_name_leaves_the_listing_intact() {
    assert_oversized_name_is_skipped("a".repeat(70_000));
}

#[test]
fn oversized_multibyte_name_leaves_the_listing_intact() {
    assert_oversized_name_is_skipped(format!("a{}b", "\u{e9}".repeat(34_999)));
}

fn assert_oversized_name_is_skipped(name: String) {
    let mut listing = Listing::new();
    let limit = "x".repeat(u16::MAX as usize);
    listing.push(&limit, true);
    assert_eq!(listing.name(0), limit);
    assert_eq!(name.len(), 70_000);
    let bytes = listing.names.len();

    let over_limit = "x".repeat(usize::from(u16::MAX) + 1);
    assert!(listing.push_entry(&over_limit, false, false).is_none());
    assert_eq!(listing.len(), 1);
    assert_eq!(listing.names.len(), bytes);

    listing.push(&name, false);

    assert_eq!(listing.len(), 1);
    assert_eq!(listing.names.len(), bytes);
    assert_eq!(listing.name(0), limit);
    listing.push("next", false);
    assert_eq!(listing.name(1), "next");
}

#[test]
fn search_index_skips_oversized_paths_before_counting_rows() {
    use crate::backend::searchindex::Index;
    use crate::backend::searchread::RowFlags;
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStringExt;

    let mut index = Index::new();
    // 5 * 13_106 + 2 = 65_532, so {parent}/ok fits at 65,535 bytes and 0xff overflows only as exact text.
    let parent = "part/".repeat(13_106) + "xx";
    let rows = [
        (OsString::from("ok"), false),
        (OsString::from_vec(vec![0xff]), false),
        (OsString::from("z"), false),
    ];

    let rows = rows.map(|(name, is_dir)| (name, RowFlags::new(is_dir, false)));
    assert!(index.push_directory(OsStr::new(&parent), &rows));
    assert_eq!(index.len(), 2);
    assert_eq!(index.path(0), format!("{parent}/ok"));
    assert_eq!(index.path(1), format!("{parent}/z"));
    assert_eq!(index.partial, Some("path-length"));
}

#[test]
fn stores_and_returns_names_in_order() {
    let mut l = Listing::new();
    l.push("alpha.txt", false);
    l.push("bin", true);
    assert_eq!(l.len(), 2);
    assert_eq!(l.name(0), "alpha.txt");
    assert_eq!(l.name(1), "bin");
    assert!(!l.is_dir(0));
    assert!(l.is_dir(1));
}

#[test]
fn the_first_plain_file_skips_folders_symlinks_and_special_files() {
    let mut l = Listing::new();
    l.push("bin", true);
    l.push("pipe", false);
    l.push("link", false);
    l.spans[2].flags |= Span::SYMLINK;
    l.push("notes.txt", false);
    l.gio_meta.push(GioMeta {
        name_off: l.spans[1].off,
        mode: 0o10644,
        size: 0,
        mtime: 0,
    });
    l.gio_meta.push(GioMeta {
        name_off: l.spans[3].off,
        mode: 0o100644,
        size: 3,
        mtime: 0,
    });
    assert_eq!(l.first_plain_file(), Some("notes.txt"));
    let mut folders = Listing::new();
    folders.push("only", true);
    assert_eq!(
        folders.first_plain_file(),
        None,
        "a folder of folders has no file to open"
    );
}

#[test]
fn a_new_listing_is_empty() {
    let l = Listing::new();
    assert_eq!(l.len(), 0);
    assert!(l.names.capacity() < (128 << 10));
}

#[test]
fn large_listing_grows_past_initial_reserve_and_trims_cleanly() {
    let mut l = Listing::new();
    for i in 0..8_000 {
        l.push(&format!("entry_with_longer_name_{i:05}.txt"), false);
    }
    assert_eq!(l.len(), 8_000);
    assert!(l.names.len() > NAME_RESERVE_BYTES);
    assert_eq!(l.name(0), "entry_with_longer_name_00000.txt");
    assert_eq!(l.name(7_999), "entry_with_longer_name_07999.txt");
    let names_capacity = l.names.capacity();
    let spans_capacity = l.spans.capacity();
    l.trim();
    assert!(l.names.capacity() < names_capacity);
    assert!(l.names.capacity() >= l.names.len());
    assert!(l.spans.capacity() < spans_capacity);
    assert!(l.spans.capacity() >= l.spans.len());
    assert_eq!(l.name(7_999), "entry_with_longer_name_07999.txt");
}

#[test]
fn locates_existing_names_without_resolving_files() {
    let base = Path::new("/listing");
    let mut listing = Listing::new();
    listing.push("first.txt", false);
    listing.push("sub/selected.txt", false);
    assert_eq!(
        listing.index_of(base, Path::new("/listing/sub/selected.txt")),
        Some(1)
    );
    listing.spans.reverse();
    assert_eq!(
        listing.index_of(base, Path::new("/listing/sub/selected.txt")),
        Some(0)
    );
    for path in [
        "",
        "sub/selected.txt",
        "/listing",
        "/listing/missing",
        "/listing-other/first.txt",
        "/listing/../listing/first.txt",
    ] {
        assert_eq!(listing.index_of(base, Path::new(path)), None, "{path}");
    }
    assert_eq!(
        listing.index_of(Path::new(""), Path::new("/first.txt")),
        None
    );
}

#[test]
fn a_select_past_the_first_window_moves_the_window_onto_it() {
    let base = Path::new("/d");
    let mut listing = Listing::new();
    for i in 0..668 {
        listing.push(&format!("row-{i:03}"), false);
    }
    assert_eq!(listing.first_start(base, None, 330), 0);
    assert_eq!(
        listing.first_start(base, Some("/d/row-167"), 330),
        0,
        "a row inside the first window keeps row 0"
    );
    assert_eq!(listing.first_start(base, Some("/d/row-329"), 330), 0);
    assert_eq!(
        listing.first_start(base, Some("/d/row-330"), 330),
        165,
        "the first row past it sits mid-window"
    );
    assert_eq!(listing.first_start(base, Some("/d/row-400"), 330), 235);
    assert_eq!(
        listing.first_start(base, Some("/d/row-667"), 330),
        338,
        "the last row clamps to a full window"
    );
    for path in ["/d/missing", "/e/row-400", "row-400", ""] {
        assert_eq!(listing.first_start(base, Some(path), 330), 0, "{path}");
    }
    assert_eq!(
        listing.first_start(base, Some("/d/row-400"), 0),
        0,
        "a list asking no rows starts nowhere else"
    );
    assert_eq!(listing.first_start(base, Some("/d/row-400"), 1), 400);
}

#[test]
fn batched_lookup_scans_names_once_and_deduplicates_matches() {
    let mut listing = Listing::new();
    for name in ["a", "sub/b", "quote\"\n"] {
        listing.push(name, false);
    }
    let paths = [
        "/listing/sub/b",
        "/listing/missing",
        "/listing/a",
        "/listing/a",
        "/listing/../listing/a",
        "/listing-other/a",
        "a",
        "/listing/quote\"\n",
    ]
    .map(String::from);
    assert_eq!(
        listing.indices_of(Path::new("/listing"), &paths),
        vec![
            ("/listing/a", 0),
            ("/listing/sub/b", 1),
            ("/listing/quote\"\n", 2)
        ]
    );
    assert!(listing.indices_of(Path::new("/listing"), &[]).is_empty());
    assert!(listing.indices_of(Path::new("relative"), &paths).is_empty());
}

#[test]
fn a_raw_named_folder_and_row_meet_their_exact_paths_and_never_their_twins() {
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    let base = Path::new(std::ffi::OsStr::from_bytes(b"/d\xff"));
    let raw = base.join(std::ffi::OsStr::from_bytes(b"z\xfe"));
    let mut listing = Listing::new();
    for name in ["x", &*raw.file_name().unwrap().exact_text()] {
        listing.push(name, false);
    }
    let paths = [
        raw.exact_text().into_owned(),
        "/d\u{fffd}/x".to_string(),
        base.join("z\u{fffd}").exact_text().into_owned(),
    ];
    assert_eq!(
        listing.indices_of(base, &paths),
        vec![(paths[0].as_str(), 1)],
        "a twin folder or twin row never matches"
    );
    assert_eq!(listing.path(base, 1), raw);
}

#[test]
fn handles_names_with_awkward_bytes() {
    let mut l = Listing::new();
    l.push("two\nlines", false);
    l.push("quote\"inside", false);
    l.push("caf\u{e9}", false);
    assert_eq!(l.name(0), "two\nlines");
    assert_eq!(l.name(1), "quote\"inside");
    assert_eq!(l.name(2), "caf\u{e9}");
}

#[test]
fn one_buffer_holds_every_name() {
    let mut l = Listing::new();
    for i in 0..1000 {
        l.push(&format!("file_{}.txt", i), false);
    }
    assert_eq!(l.len(), 1000);
    assert_eq!(l.name(999), "file_999.txt");
}

#[test]
fn a_vfat_or_exfat_device_stays_serial_while_anything_else_threads() {
    let vfat = "30 1 8:17 / /media/stick rw - vfat /dev/sdb1 rw\n";
    let nfs = "31 1 0:45 / /media/nas rw - nfs nas:/share rw\n";
    let fuse = "32 1 0:46 / /media/cloud rw - fuse.rclone remote: rw\n";
    let mut l = Listing::new();
    l.base_dev = 0x811;
    assert!(
        !l.threaded_cached_with(vfat),
        "a slow vfat pass stays serial"
    );
    let mut l = Listing::new();
    l.base_dev = 45;
    assert!(
        l.threaded_cached_with(nfs),
        "a slow nfs pass keeps today's threads"
    );
    let mut l = Listing::new();
    l.base_dev = 46;
    assert!(
        l.threaded_cached_with(fuse),
        "a slow fuse pass keeps today's threads"
    );
    let l = Listing::new();
    assert!(l.threaded_cached_with(vfat), "no match threads as today");
}

#[test]
fn only_vfat_and_exfat_fstypes_stay_serial() {
    assert!(!threaded_for_fstype(Some("vfat")), "vfat stays serial");
    assert!(!threaded_for_fstype(Some("exfat")), "exfat stays serial");
    assert!(
        threaded_for_fstype(Some("fuse")),
        "fuse keeps today's threads"
    );
    assert!(
        threaded_for_fstype(Some("cifs")),
        "cifs keeps today's threads"
    );
    assert!(
        threaded_for_fstype(Some("nfs")),
        "nfs keeps today's threads"
    );
    assert!(
        threaded_for_fstype(Some("ext4")),
        "ext4 keeps today's threads"
    );
    assert!(threaded_for_fstype(None), "unknown keeps today's threads");
}

#[test]
fn a_same_path_relist_counts_added_plus_removed_names() {
    let mut old = Listing::new();
    for name in ["a", "b", "c"] {
        old.push(name, false);
    }
    let mut same = Listing::new();
    for name in ["a", "b", "c"] {
        same.push(name, false);
    }
    assert_eq!(changed_count(&old, &same), 0);
    let mut renamed = Listing::new();
    for name in ["a", "b", "d"] {
        renamed.push(name, false);
    }
    assert_eq!(
        changed_count(&old, &renamed),
        2,
        "one added plus one removed"
    );
    let mut grown = Listing::new();
    for name in ["a", "b", "c", "d", "e"] {
        grown.push(name, false);
    }
    assert_eq!(changed_count(&old, &grown), 2);
}

#[test]
fn empty_listing_reserves_no_heap_until_populated() {
    let mut empty = Listing::empty();
    assert_eq!(empty.len(), 0);
    assert_eq!(empty.names.capacity(), 0);
    assert_eq!(empty.spans.capacity(), 0);
    assert_eq!(empty.gio_meta.capacity(), 0);
    empty.push("alpha", false);
    empty.push("beta", true);
    assert_eq!(empty.len(), 2);
    assert_eq!(empty.name(0), "alpha");
    assert_eq!(empty.name(1), "beta");
    assert!(!empty.is_dir(0));
    assert!(empty.is_dir(1));
}
