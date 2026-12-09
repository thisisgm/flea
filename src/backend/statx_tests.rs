use super::calls::watch;
use super::*;
use crate::backend::listing::Listing;
use crate::backend::meta;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, MetadataExt};
use std::time::UNIX_EPOCH;

// What every listing row stat must pass: lstat, or stat through a symlink, and neither may mount (#486).
const LSTAT: i32 = AT_SYMLINK_NOFOLLOW | AT_NO_AUTOMOUNT;
const STAT: i32 = AT_NO_AUTOMOUNT;

fn fixture(tag: &str) -> TestDir {
    let d = TestDir::new(tag);
    std::fs::write(d.join("file.txt"), "x").unwrap();
    std::fs::create_dir(d.join("autodir")).unwrap();
    symlink("autodir", d.join("linkdir")).unwrap();
    d
}

fn listing(names: &[(&str, bool, bool)]) -> Listing {
    let mut l = Listing::new();
    for (name, is_dir, is_symlink) in names {
        l.push_entry(name, *is_dir, *is_symlink);
    }
    l
}

#[test]
fn gh486_every_flag_set_gains_no_automount_and_keeps_the_callers_bits() {
    assert_eq!(
        (
            AT_FDCWD,
            AT_SYMLINK_NOFOLLOW,
            AT_NO_AUTOMOUNT,
            AT_EMPTY_PATH,
            AT_STATX_DONT_SYNC
        ),
        (
            libc::AT_FDCWD,
            libc::AT_SYMLINK_NOFOLLOW,
            libc::AT_NO_AUTOMOUNT,
            libc::AT_EMPTY_PATH,
            libc::AT_STATX_DONT_SYNC
        )
    );
    assert_eq!(
        (STATX_ROW, STATX_BTIME),
        (libc::STATX_ALL, libc::STATX_BTIME)
    );
    for flags in [0, AT_SYMLINK_NOFOLLOW, AT_EMPTY_PATH | AT_STATX_DONT_SYNC] {
        let mut seen = None;
        let out = call_with(7, c"row", flags, STATX_ROW, |fd, _, got, mask, _| {
            seen = Some((fd, got, mask));
            -1
        });
        assert!(out.is_none(), "a failed call answers nothing");
        assert_eq!(seen, Some((7, flags | AT_NO_AUTOMOUNT, STATX_ROW)));
    }
}

#[test]
fn gh486_a_row_reads_what_std_metadata_read_for_the_same_entry() {
    let d = fixture("statx-std");
    for name in ["file.txt", "autodir", "linkdir"] {
        let path = d.join(name);
        let ours = entry(&path).unwrap();
        let std = std::fs::symlink_metadata(&path).unwrap();
        assert_eq!(
            (ours.dev, ours.ino, ours.size, ours.mode),
            (std.dev(), std.ino(), std.size(), std.mode()),
            "{name}"
        );
        assert_eq!(ours.mtime, (std.mtime(), std.mtime_nsec()), "{name}");
        assert_eq!(ours.ctime, (std.ctime(), std.ctime_nsec()), "{name}");
        assert_eq!(
            ours.birth,
            crate::backend::birthtime::get(&path).map(|time| time.0),
            "{name}"
        );
        let std_birth = std.created().ok().map(|created| {
            assert!(
                ours.birth.is_some(),
                "{name}: filesystem reports birth time"
            );
            let nanos = match created.duration_since(UNIX_EPOCH) {
                Ok(after) => after.as_nanos() as i128,
                Err(before) => -(before.duration().as_nanos() as i128),
            };
            nanos.div_euclid(1_000_000_000) as i64
        });
        assert_eq!(ours.birth, std_birth, "{name}");
        assert_eq!(
            (ours.is_dir(), ours.is_symlink()),
            (std.is_dir(), std.file_type().is_symlink()),
            "{name}"
        );
    }
    let through = target(&d.join("linkdir")).unwrap();
    assert_eq!(
        through.ino,
        std::fs::metadata(d.join("linkdir")).unwrap().ino()
    );
    assert!(through.is_dir(), "a link to a folder follows to the folder");
    symlink("nowhere", d.join("broken")).unwrap();
    assert!(
        target(&d.join("broken")).is_none(),
        "a broken link has no target"
    );
    assert!(
        entry(&d.join("broken")).is_some_and(|m| m.is_symlink()),
        "but is itself a row"
    );
    assert!(
        entry(&d.join("absent")).is_none(),
        "a vanished row answers nothing"
    );
}

#[test]
fn gh486_the_window_and_sort_passes_stat_no_row_with_automount() {
    let d = fixture("statx-meta");
    let w = watch(d.path());
    let l = listing(&[
        ("autodir", true, false),
        ("file.txt", false, false),
        ("linkdir", false, true),
    ]);
    let (metas, _) = meta::stat_range(d.path(), &l, 0, 3);
    assert!(
        metas[0].mode & meta::S_IFMT == 0o040000 && metas[2].target_is_dir,
        "the folder and the linked folder still draw as folders"
    );
    assert_eq!(w.flags_for("autodir"), [LSTAT]);
    assert_eq!(w.flags_for("file.txt"), [LSTAT]);
    assert_eq!(
        w.flags_for("linkdir"),
        [LSTAT, STAT],
        "the symlink's own lstat, then its one follow-stat"
    );
    drop(w);
    let w = watch(d.path());
    let (stats, _) = meta::stat_all(d.path(), &l);
    assert_eq!(stats[1].size, 1);
    for name in ["autodir", "file.txt", "linkdir"] {
        assert_eq!(w.flags_for(name), [LSTAT], "the sort pass, {name}");
    }
    drop(w);
    let w = watch(d.path());
    let rows = meta::window_rows(&l, 0, 3);
    let (metas, _) = meta::stat_window_rows(d.path(), &rows, false);
    assert!(metas[2].target_is_dir);
    assert_eq!(
        w.flags_for("linkdir"),
        [LSTAT, STAT],
        "a remote worker's uncached window"
    );
}

#[test]
fn gh486_a_cached_gio_symlink_follows_without_automount() {
    let d = fixture("statx-gio");
    let text = "smb://h/share/autodir\t40\t(directory)\ttime::modified=100 unix::mode=16832\nsmb://h/share/linkdir\t7\t(symlink)\tstandard::is-symlink=TRUE standard::symlink-target=autodir time::modified=100 unix::mode=41471\n";
    let l =
        crate::backend::gvfslist::build_listing(text, false, d.path().to_str().unwrap()).unwrap();
    let w = watch(d.path());
    let (metas, _) = meta::stat_range(d.path(), &l, 0, 2);
    assert!(metas[1].target_is_dir);
    assert_eq!(
        w.flags_for("autodir"),
        [] as [i32; 0],
        "a cached folder pays no stat"
    );
    assert_eq!(w.flags_for("linkdir"), [STAT]);
    drop(w);
    let w = watch(d.path());
    let (metas, _) = meta::stat_window_rows(d.path(), &meta::window_rows(&l, 0, 2), false);
    assert!(metas[1].target_is_dir);
    assert_eq!(
        w.flags_for("linkdir"),
        [STAT],
        "a remote worker's cached window"
    );
}

#[test]
fn gh486_peek_facts_stat_without_automount() {
    let d = fixture("statx-peek");
    let w = watch(d.path());
    let facts = crate::backend::peekdetail::fields(d.path().to_str().unwrap(), "file.txt", true);
    let mode = std::fs::symlink_metadata(d.join("file.txt"))
        .unwrap()
        .mode();
    assert_eq!(facts, format!(r#","s":1,"p":{mode}"#));
    assert_eq!(w.flags_for("file.txt"), [LSTAT]);
}

#[test]
fn gh486_production_row_stats_use_the_no_automount_wrapper() {
    for (file, source) in [
        ("meta.rs", include_str!("meta.rs")),
        ("listpaths.rs", include_str!("listpaths.rs")),
        ("peekdetail.rs", include_str!("peekdetail.rs")),
        ("searchrowcache.rs", include_str!("searchrowcache.rs")),
        ("searchrowstamp.rs", include_str!("searchrowstamp.rs")),
    ] {
        let production = source.split("\n#[cfg(test)]\nmod tests {").next().unwrap();
        let calls: String = production
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect();
        assert!(
            !calls.contains("metadata("),
            "{file} must use statx::entry or statx::target for row stats"
        );
    }
}

#[test]
fn relative_statx_matches_full_path_and_requests_only_the_fields_each_pass_reads() {
    use super::calls::Call;
    use std::fs::File;
    use std::os::fd::AsRawFd;

    let d = fixture("statx-relative");
    let long = "x".repeat(240);
    d.file(&long, "long");
    let dir = File::open(d.path()).unwrap();
    for name in [&long, "linkdir", "missing"] {
        let c_name = CString::new(name).unwrap();
        let direct = statx_at(dir.as_raw_fd(), &c_name, STATX_ROW).map(|out| out.facts());
        assert_eq!(direct, entry(&d.join(name)), "{name}");
        assert_eq!(
            statx_at(dir.as_raw_fd(), &c_name, STATX_SORT).map(|out| out.size_and_mtime()),
            direct.map(|facts| (facts.size, facts.mtime.0)),
            "{name}"
        );
    }
    assert_eq!(STATX_SORT, libc::STATX_SIZE | libc::STATX_MTIME);

    let w = watch(d.path());
    let l = listing(&[(&long, false, false), ("file.txt\0tail", false, false)]);
    let (rows, _) = meta::stat_range(d.path(), &l, 0, 2);
    let (stats, _) = meta::stat_all(d.path(), &l);
    assert_eq!((rows[0].size, stats[0].size), (4, 4));
    assert_eq!((rows[1].mode, stats[1].size, stats[1].mtime), (0, 0, 0));
    assert!(w.for_name("file.txt").is_empty());
    assert_eq!(
        w.for_name(&long),
        [
            Call {
                relative: true,
                flags: LSTAT,
                mask: STATX_ROW
            },
            Call {
                relative: true,
                flags: LSTAT,
                mask: STATX_SORT
            },
        ]
    );
}
