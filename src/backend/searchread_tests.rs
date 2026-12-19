use super::*;
use crate::backend::testdir::TestDir;
use std::ffi::OsString;

pub(crate) fn read(dir: &Path) -> std::io::Result<Directory> {
    read_with(dir, false)
}

// An explicitly chosen scope may be a symlink; recursively discovered directories may not.
pub(crate) fn read_root(dir: &Path) -> std::io::Result<Directory> {
    read_observing(
        dir,
        false,
        |_| {},
        ReadOptions { follow: true },
        || false,
        |_| {
            Ok(OpenDirectory::Read {
                watch_failed: false,
            })
        },
    )
}

fn read_with(dir: &Path, unknown: bool) -> std::io::Result<Directory> {
    read_observing(
        dir,
        unknown,
        |_| {},
        ReadOptions::default(),
        || false,
        |_| {
            Ok(OpenDirectory::Read {
                watch_failed: false,
            })
        },
    )
}

#[test]
fn arm_oflags_search_refuses_symlinks_unless_following_is_requested() {
    let dir = TestDir::new("arm-oflags-search");
    let target = dir.dir("target");
    std::fs::write(target.join("file"), "body").unwrap();
    let link = dir.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(
        read(&link).is_err(),
        "a directory symlink must be refused at open"
    );
    let followed = read_root(&link).unwrap();
    assert!(followed.partial.is_none());
    assert_eq!(
        followed.entries().collect::<Vec<_>>(),
        [(OsStr::new("file"), false)]
    );
    let plain = dir.file("plain", "body");
    assert!(
        read(&plain).is_err(),
        "a regular file must be refused as a directory"
    );
}

#[test]
fn search_typed_entries_never_call_the_metadata_fallback() {
    for dtype in [1, 2, 4, 6, 8, 10, 12] {
        assert_eq!(
            directory_type(dtype, || panic!("typed entries must not stat")).unwrap(),
            dtype == 4
        );
    }
    let d = TestDir::new("searchtyped");
    d.file("file", "");
    d.dir("dir");
    std::os::unix::fs::symlink(d.join("dir"), d.join("link")).unwrap();
    let read = read(d.path()).unwrap();
    assert_eq!(read.stats, 0);
    assert!(read.partial.is_none());
    let forced = read_with(d.path(), true).unwrap();
    assert_eq!(forced.stats, forced.len());
    let mut normal = owned_entries(&read);
    let mut unknown = owned_entries(&forced);
    normal.sort();
    unknown.sort();
    assert_eq!(normal, unknown);
    assert!(normal.contains(&(OsString::from("link"), false)));
}

#[test]
fn search_read_spans_several_getdents_buffers() {
    let d = TestDir::new("searchmany");
    // 4000 names of 60 bytes require over two full 128 KiB reads.
    for i in 0..4000 {
        let name = format!("{i:04}-{}", "n".repeat(55));
        if i % 7 == 0 {
            d.dir(&name);
        } else {
            d.file(&name, "");
        }
    }
    let read = read(d.path()).unwrap();
    assert!(read.partial.is_none());
    assert_eq!(read.stats, 0);
    let mut got = owned_entries(&read);
    got.sort();
    let mut want: Vec<(OsString, bool)> = std::fs::read_dir(d.path())
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), entry.file_type().unwrap().is_dir())
        })
        .collect();
    want.sort();
    // The sandbox root also holds its own marker file.
    assert_eq!(got.len(), 4001);
    assert_eq!(got, want);
    let forced = read_with(d.path(), true).unwrap();
    assert_eq!(forced.stats, want.len());
    let mut unknown = owned_entries(&forced);
    unknown.sort();
    assert_eq!(unknown, want);
}

#[test]
fn search_unknown_type_failure_is_not_a_complete_entry() {
    assert!(directory_type(0, || Err(std::io::Error::from_raw_os_error(13))).is_err());
}

fn owned_entries(dir: &Directory) -> Vec<(OsString, bool)> {
    dir.entries()
        .map(|(name, kind)| (name.to_owned(), kind))
        .collect()
}

#[test]
fn search_read_arena_preserves_raw_names_and_dot_hidden() {
    let fixture = TestDir::new("search-arena");
    let raw = OsStr::from_bytes(b"raw-\xff");
    let hidden = OsStr::from_bytes(b"hide-\xfe");
    std::fs::write(fixture.path().join(raw), "").unwrap();
    std::fs::create_dir(fixture.path().join(hidden)).unwrap();
    std::fs::write(fixture.path().join(".hidden"), b"hide-\xfe\n").unwrap();

    let dir = read(fixture.path()).unwrap();
    let mut offset = 0;
    for (name, _) in dir.entries() {
        assert_eq!(name.as_bytes().as_ptr(), dir.names[offset..].as_ptr());
        offset += name.len();
    }
    assert_eq!(offset, dir.names.len());

    let facts = |show| {
        dir.visible_entries(show)
            .map(|(name, flags)| (name, flags.is_dir(), flags.rule_hidden()))
            .collect::<Vec<_>>()
    };
    let visible = facts(false);
    assert!(visible.contains(&(raw, false, false)));
    assert!(!visible
        .iter()
        .any(|(name, _, _)| *name == hidden || *name == ".hidden"));
    let all = facts(true);
    assert!(all.contains(&(hidden, true, true)));
    assert!(all.contains(&(OsStr::new(".hidden"), false, false)));
}

#[test]
fn search_read_into_resets_dirty_directory() {
    let d = TestDir::new("search-read-reuse");
    let dirty = d.dir("dirty");
    let clean = d.dir("clean");
    d.file("dirty/.hidden", "visible\n");
    d.file("dirty/visible", "");
    d.file("dirty/old", "");
    d.file("clean/visible", "");
    let mut out = Directory::default();
    let first = File::open(dirty).expect("open first directory");
    read_file_into(&first, true, |_| {}, || false, true, &mut out);
    assert!(out.dot_hidden.is_some());
    assert!(out.stats > 0);
    out.partial = Some("cancelled");
    out.skipped = true;

    let second = File::open(clean).expect("open second directory");
    read_file_into(&second, false, |_| {}, || false, false, &mut out);
    assert_eq!(out.partial, None);
    assert!(!out.skipped);
    assert!(!out.watch_failed);
    assert!(out.dot_hidden.is_none());
    assert_eq!(out.stats, 0);
    assert_eq!(
        out.entries().collect::<Vec<_>>(),
        [(OsStr::new("visible"), false)]
    );
    assert_eq!(out.visible_entries(false).count(), 1);
}

#[test]
fn known_symlinks_need_no_stat_and_unknown_symlinks_use_nofollow() {
    assert!(matches!(
        entry_kind(10, |_| panic!("DT_LNK must not stat")).unwrap(),
        EntryKind::Symlink
    ));
    let mut calls = 0;
    let kind = entry_kind(0, |flags| {
        calls += 1;
        assert_eq!(flags, AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT);
        Ok(0o120777)
    })
    .unwrap();
    assert_eq!(calls, 1);
    assert!(matches!(kind, EntryKind::Symlink));
}
