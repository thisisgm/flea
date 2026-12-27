use super::*;

#[test]
fn rename_source_identity_uses_the_displayed_symlink_inode_without_following_it() {
    use std::os::unix::fs::MetadataExt;
    let root = super::super::testdir::TestDir::new("row-rename-source");
    let target = root.file("target.txt", "original bytes");
    let link = root.join("link.txt");
    root.assert_contains(&link);
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let mut listing = Listing::new();
    listing.push("link.txt", false);
    let (metas, ms) = super::super::meta::stat_range(root.path(), &listing, 0, 1);
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let line = rows_line(
        root.path(),
        &listing,
        &metas,
        crate::backend::rows::Window { start: 0, ms },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    let line = super::super::rowguard::stamped(line, 1);
    let flea::protocol::Reply::Rows { rows, .. } = flea::protocol::parse_reply(&line).unwrap()
    else {
        panic!("rows receipt")
    };
    let meta = link.symlink_metadata().unwrap();
    assert_eq!(
        rows[0].source,
        Some(format!(
            "{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.mode() & 0o170000
        ))
    );
    assert_ne!(meta.ino(), target.symlink_metadata().unwrap().ino());
}

// Literal databases, so a serialiser test never depends on the box's /usr/share/mime.
pub(super) fn dbs() -> (Db, Names, Aliases, Thumbnailers, Kinds) {
    // The glob names the alias and the thumbnailer the canonical type, so a dropped aliases argument reddens.
    let aliases = Aliases::from_str("image/pjpeg image/jpeg\n");
    let spec = "[Thumbnailer Entry]\nTryExec=/bin/sh\nExec=/bin/sh %i %o\nMimeType=image/jpeg;\n";
    let thumbs =
        Thumbnailers::from_entries(&[("t.thumbnailer".to_string(), spec.to_string())], &aliases);
    // Seeded under the canonical name, the same one kind_for reaches through aliases.canonical first.
    let kinds = Kinds::from_pairs(&[
        ("text/plain", Some("Plain Text Document")),
        ("image/jpeg", Some("JPEG Image")),
    ]);
    (
        Db::from_str("50:text/plain:*.txt\n50:image/pjpeg:*.jpg\n"),
        Names::from_str("text/plain:text-x-generic\n"),
        aliases,
        thumbs,
        kinds,
    )
}

#[test]
fn emits_a_rows_line_with_escaped_names() {
    let mut l = Listing::new();
    l.push("say \"hi\".txt", false);
    l.push("sub", true);
    let metas = vec![
        Meta {
            ino: None,
            birth: None,
            size: 12,
            mtime: 1787790423,
            mode: 33188,
            target_is_dir: false,
            target: String::new(),
            dev: 0,
            watch: None,
        },
        Meta {
            ino: None,
            birth: None,
            size: 4096,
            mtime: 1787790424,
            mode: 16877,
            target_is_dir: false,
            target: String::new(),
            dev: 42,
            watch: None,
        },
    ];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let s = rows_line(
        std::path::Path::new("/nonexistent"),
        &l,
        &metas,
        crate::backend::rows::Window { start: 0, ms: 1.25 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    assert!(s.starts_with(r#"{"t":"rows","start":0,"rows":["#));
    assert!(s.contains(
        r#""n":"say \"hi\".txt","d":false,"s":12,"m":1787790423,"b":null,"p":33188,"i":"text-x-generic","t":false,"k":0"#
    ));
    assert!(s.contains(r#""n":"sub","d":true,"s":4096,"m":1787790424,"b":null,"p":16877,"i":"folder","t":false,"k":1,"v":42"#));
    assert!(s.ends_with(r#"],"kinds":["Plain Text Document","Folder"],"ms":1.250}"#));
}

#[test]
fn a_window_at_a_nonzero_start_names_the_right_rows() {
    let mut l = Listing::new();
    l.push("zero.txt", false);
    l.push("one.txt", false);
    l.push("two-dir", true);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 7,
        mtime: 8,
        mode: 9,
        target_is_dir: false,
        target: String::new(),
        dev: 77,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let mounts = "1 0 0:77 / / rw - ext4 /dev/fixture rw\n";
    assert_eq!(
        rows_line_in(
            std::path::Path::new("/nonexistent"),
            mounts,
            &l,
            &metas,
            crate::backend::rows::Window { start: 2, ms: 0.0 },
            crate::backend::rows::Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &thumbs,
                kinds: &mut kinds
            }
        ),
        r#"{"t":"rows","start":2,"rows":[{"n":"two-dir","d":true,"s":7,"m":8,"b":null,"p":9,"i":"folder","t":false,"k":0,"v":77}],"kinds":["Folder"],"ms":0.000}"#
    );
}

#[test]
fn a_start_past_the_end_emits_no_rows() {
    let mut l = Listing::new();
    l.push("only.txt", false);
    let metas = vec![Meta {
        ino: None,
        birth: None,
        size: 1,
        mtime: 2,
        mode: 3,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    // run.rs clamps start to l.len() before calling rows_line, see docs/protocol.md.
    assert_eq!(
        rows_line(
            std::path::Path::new("/nonexistent"),
            &l,
            &metas,
            crate::backend::rows::Window { start: 1, ms: 0.0 },
            crate::backend::rows::Services {
                mime: &mime,
                icons: &icons,
                aliases: &aliases,
                thumbs: &thumbs,
                kinds: &mut kinds
            }
        ),
        r#"{"t":"rows","start":1,"rows":[],"kinds":[],"ms":0.000}"#
    );
}

#[test]
fn creation_time_is_serialized_from_the_window_metadata_without_a_filesystem_read() {
    let mut listing = Listing::new();
    listing.push("absent", false);
    let meta = [Meta {
        ino: None,
        birth: Some(123),
        size: 1,
        mtime: 999,
        mode: 0o100644,
        target_is_dir: false,
        target: String::new(),
        dev: 0,
        watch: None,
    }];
    let (mime, icons, aliases, thumbs, mut kinds) = dbs();
    let line = rows_line(
        std::path::Path::new("/nonexistent"),
        &listing,
        &meta,
        crate::backend::rows::Window { start: 0, ms: 0.0 },
        crate::backend::rows::Services {
            mime: &mime,
            icons: &icons,
            aliases: &aliases,
            thumbs: &thumbs,
            kinds: &mut kinds,
        },
    );
    let document = crate::jsondoc::parse(&line).unwrap();
    let row = &document.get("rows").unwrap().as_array().unwrap()[0];
    assert_eq!(row.get("b").unwrap().as_f64(), Some(123.0));
    assert_eq!(row.get("m").unwrap().as_f64(), Some(999.0));
}
