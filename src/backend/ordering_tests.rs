use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn sort_requires_a_key_while_list_keeps_its_default() {
    let d = TestDir::new("sort-key");
    let mut listing = Listing::new();
    listing.push("z.txt", false);
    listing.push("a.txt", false);
    let db = Db::from_str("50:text/plain:*.txt\n");
    for line in [
        r#"{"c":"sort"}"#,
        r#"{"c":"sort","by":null}"#,
        r#"{"c":"sort","by":true}"#,
        r#"{"c":"sort","by":""}"#,
        r#"{"c":"sort","by":"mode"}"#,
        r#"{"c":"sort","by":"mode","foldersFirst":false}"#,
        r#"{"c":"sort","by":"mode","groupByKind":true}"#,
    ] {
        assert_eq!(
            request(&mut listing, d.path(), &db, line).unwrap_err(),
            "no such sort key; send name, size, mtime, btime or kind"
        );
        assert_eq!(
            (listing.name(0), listing.name(1)),
            ("z.txt", "a.txt"),
            "a refused sort leaves the existing order intact: {}",
            line
        );
    }
    request(&mut listing, d.path(), &db, r#"{"c":"list"}"#).unwrap();
    assert_eq!((listing.name(0), listing.name(1)), ("a.txt", "z.txt"));
}

#[test]
fn folder_toggle_and_grouping_change_real_order() {
    let d = TestDir::new("ordering");
    d.dir("z-folder");
    d.file("b.txt", "text");
    d.file("c.jpg", "photo");
    let mut l = Listing::new();
    l.push("z-folder", true);
    l.push("b.txt", false);
    l.push("c.jpg", false);
    let db = Db::from_str("50:image/jpeg:*.jpg\n50:text/plain:*.txt\n");
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        false,
        false,
        false,
    )
    .unwrap();
    assert_eq!(l.name(0), "b.txt");
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        true,
        true,
        false,
    )
    .unwrap();
    assert_eq!(l.name(0), "z-folder");
    assert_eq!(l.name(1), "c.jpg");
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "kind",
            desc: false,
        },
        false,
        false,
        false,
    )
    .unwrap();
    assert_eq!(l.name(0), "c.jpg");
    assert!(ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "bad",
            desc: false
        },
        false,
        false,
        false
    )
    .is_err());
}

#[test]
fn an_anchor_answers_its_index_in_every_order() {
    let d = TestDir::new("ordering-anchor");
    d.file("b.txt", "xx");
    d.file("a.txt", "xxxx");
    d.file("c.jpg", "x");
    d.dir("z-folder");
    // Distinct mtimes with no clock dependence: touch -d is coreutils, always on a Linux box.
    for (name, date) in [
        ("b.txt", "2020-01-01"),
        ("a.txt", "2020-01-02"),
        ("c.jpg", "2020-01-03"),
        ("z-folder", "2020-01-04"),
    ] {
        let status = std::process::Command::new("touch")
            .args([
                "-d".to_string(),
                date.to_string(),
                d.join(name).to_string_lossy().into_owned(),
            ])
            .status()
            .expect("touch sets the fixture mtime");
        assert!(status.success(), "touch -d {date} on {name}");
    }
    let db = Db::from_str("50:image/jpeg:*.jpg\n50:text/plain:*.txt\n");
    let pushed = || {
        let mut l = Listing::new();
        for (name, dir) in [
            ("b.txt", false),
            ("a.txt", false),
            ("c.jpg", false),
            ("z-folder", true),
        ] {
            l.push(name, dir);
        }
        l
    };
    // The sort arm's own composition: order first, then locate the anchor in the new order.
    let index_of = |l: &Listing, anchor: &str| {
        l.index_of(d.path(), &d.path().join(anchor))
            .map(|index| index as isize)
            .unwrap_or(-1)
    };
    // (by, desc, folders, groups, anchor, want, and the order want is read off)
    for (by, desc, folders, groups, anchor, want, order) in [
        (
            "name",
            false,
            true,
            false,
            "a.txt",
            1,
            "[z-folder, a.txt, b.txt, c.jpg]",
        ),
        (
            "name",
            true,
            true,
            false,
            "a.txt",
            3,
            "[z-folder, c.jpg, b.txt, a.txt]",
        ),
        (
            "name",
            false,
            false,
            false,
            "a.txt",
            0,
            "[a.txt, b.txt, c.jpg, z-folder]",
        ),
        (
            "name",
            true,
            false,
            false,
            "z-folder",
            0,
            "[z-folder, c.jpg, b.txt, a.txt]",
        ),
        (
            "name",
            false,
            false,
            true,
            "a.txt",
            2,
            "[z-folder, c.jpg, a.txt, b.txt]",
        ),
        (
            "kind",
            false,
            true,
            false,
            "c.jpg",
            1,
            "[z-folder, c.jpg, a.txt, b.txt]",
        ),
        (
            "size",
            false,
            true,
            false,
            "b.txt",
            2,
            "[z-folder, c.jpg, b.txt, a.txt]",
        ),
        (
            "size",
            true,
            true,
            false,
            "a.txt",
            1,
            "[z-folder, a.txt, b.txt, c.jpg]",
        ),
        (
            "mtime",
            false,
            true,
            false,
            "a.txt",
            2,
            "[z-folder, b.txt, a.txt, c.jpg]",
        ),
        (
            "mtime",
            false,
            false,
            false,
            "a.txt",
            1,
            "[b.txt, a.txt, c.jpg, z-folder]",
        ),
    ] {
        let mut l = pushed();
        ordered(
            &mut l,
            d.path(),
            &db,
            SortKey { by, desc },
            folders,
            groups,
            false,
        )
        .unwrap();
        assert_eq!(
            index_of(&l, anchor),
            want,
            "{by} desc={desc} folders={folders} groups={groups} should order {order}"
        );
    }
    // Files alone by walked bytes, no folder to place: [c.jpg(1), b.txt(2), a.txt(4)].
    let mut l = Listing::new();
    for (name, dir) in [("b.txt", false), ("a.txt", false), ("c.jpg", false)] {
        l.push(name, dir);
    }
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "size",
            desc: false,
        },
        false,
        false,
        false,
    )
    .unwrap();
    assert_eq!(
        (l.name(0), l.name(1), l.name(2)),
        ("c.jpg", "b.txt", "a.txt")
    );
    assert_eq!(index_of(&l, "b.txt"), 1);
    // Gone or foreign anchors answer -1, never a row.
    let mut l = pushed();
    ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "name",
            desc: false,
        },
        true,
        false,
        false,
    )
    .unwrap();
    assert_eq!(index_of(&l, "gone.txt"), -1);
    assert!(l
        .index_of(d.path(), std::path::Path::new("/elsewhere/a.txt"))
        .is_none());
    assert!(l
        .index_of(d.path(), std::path::Path::new("relative/a.txt"))
        .is_none());
    // A refused key stays refused with an anchor on it, and the order stands.
    let before = l.name(0).to_string();
    let line = format!(
        r#"{{"c":"sort","by":"mode","anchor":"{}"}}"#,
        d.join("a.txt").display()
    );
    assert_eq!(
        request(&mut l, d.path(), &db, &line).unwrap_err(),
        "no such sort key; send name, size, mtime, btime or kind"
    );
    assert_eq!(l.name(0), before);
}

#[test]
fn size_without_folders_first_interleaves_by_walked_size() {
    let d = TestDir::new("ordering-sizeflat");
    // The walk counts mid's own entry, one 4 KiB block on ext4 and a few bytes on btrfs or tmpfs, so big.bin outweighs either.
    d.file("big.bin", &"x".repeat(64 * 1024));
    d.file("small.bin", "12345");
    d.dir("mid");
    d.file("mid/inside", &"x".repeat(100));
    let mut l = Listing::new();
    l.push("big.bin", false);
    l.push("mid", true);
    l.push("small.bin", false);
    let db = Db::from_str("50:application/octet-stream:*.bin\n");
    let (_, _, seed) = ordered(
        &mut l,
        d.path(),
        &db,
        SortKey {
            by: "size",
            desc: false,
        },
        false,
        false,
        false,
    )
    .unwrap();
    // A build still keying folders at 0 answers mid first; walked it sits between the files.
    assert_eq!(
        (l.name(0), l.name(1), l.name(2)),
        ("small.bin", "mid", "big.bin")
    );
    assert_eq!(seed.len(), 3, "the seed arrives in final row order");
    assert!(
        seed[0].is_none() && seed[2].is_none(),
        "file rows seed nothing"
    );
    let mid = seed[1]
        .expect("the folder row carries its walked size")
        .size;
    assert!(
        !mid.partial && mid.bytes > 100,
        "the seed is the whole walk, not a floor"
    );
}

#[test]
fn issue_535_btime_and_created_sort_respect_groups_and_keep_missing_explicit() {
    let d = TestDir::new("ordering-btime");
    d.dir("z-folder");
    d.file("b-photo.jpg", "photo");
    d.file("a-note.txt", "note");
    let mut l = Listing::new();
    l.push("z-folder", true);
    l.push("a-note.txt", false);
    l.push("b-photo.jpg", false);
    l.push("absent.txt", false);
    let db = Db::from_str("50:image/jpeg:*.jpg\n50:text/plain:*.txt\n");
    request(
        &mut l,
        d.path(),
        &db,
        r#"{"c":"sort","by":"created","desc":true,"foldersFirst":true,"groupByKind":true}"#,
    )
    .unwrap();
    // Folders stay first, images second, other files third; inside other files, present precedes absent when descending.
    assert_eq!(l.name(0), "z-folder");
    assert_eq!(l.name(1), "b-photo.jpg");
    if crate::backend::birthtime::get(&d.join("a-note.txt")).is_some() {
        assert_eq!((l.name(2), l.name(3)), ("a-note.txt", "absent.txt"));
    }
}

#[test]
fn kind_sort_with_custom_directory_mime_keeps_total_order() {
    let db = Db::from_str("50:inode/directory:*.zzz\n50:inode/directory:*.aaa\n");
    for desc in [false, true] {
        let mut l = Listing::new();
        for i in 0..30 {
            let (s, d) = [("a.zzz", false), ("b", true), ("c.aaa", false)][i % 3];
            l.push(&format!("{i}{s}"), d);
        }
        let req = format!(r#"{{"c":"sort","by":"kind","desc":{desc},"foldersFirst":false}}"#);
        request(&mut l, Path::new("/"), &db, &req).unwrap();
        assert_eq!(l.is_dir(0), !desc);
    }
}
