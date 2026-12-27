use super::*;
use crate::backend::{iomount, mountinfo};

#[test]
fn parse_majmin_matches_dev_majmin_across_wide_device_numbers() {
    for (major, minor) in [
        (0u64, 0u64),
        (0, 45),
        (8, 17),
        (259, 1),
        (4095, 255),
        (4096, 256),
        (0x12345, 0x23456),
        (u32::MAX as u64, u32::MAX as u64),
    ] {
        let dev = ((major & 0xfff) << 8)
            | ((major & !0xfff) << 32)
            | (minor & 0xff)
            | ((minor & !0xff) << 12);
        let text = mountinfo::dev_majmin(dev);
        assert_eq!(text, format!("{major}:{minor}"));
        assert_eq!(parse_majmin(&text), Some(dev), "round-trip {text}");
    }
    for bad in ["", "8", "8:", ":1", "08:1", "8:01", "+8:1", "a:1", "8:1:2"] {
        assert_eq!(parse_majmin(bad), None, "reject {bad:?}");
    }
}

#[test]
fn table_matches_raw_lookups_on_stacked_escaped_and_unnormalized_paths() {
    let body = "\
1 0 8:1 / / rw - ext4 /dev/sda1 rw
2 1 0:9 / /home/pi/My\\040Drive rw - fuse.rclone remote: rw
3 2 0:10 / /home/pi/My\\040Drive/nested rw,noexec - cifs //nas/share rw,posix
4 2 0:10 / /home/pi/My\\040Drive/nested rw - cifs //nas/share rw
5 1 8:17 / /mnt/usb rw,noexec - exfat /dev/sdb1 rw
";
    let table = MountTable::parse(body);

    for path in [
        "/elsewhere",
        "/home/pi/My Drive/file",
        "/home/pi/My Drive/nested/file",
        "//home/pi/My Drive/nested/file",
        "/home/./pi/My Drive/nested/file",
        "/mnt/usb/Launcher",
        "/mnt/usb2/Launcher",
    ] {
        let p = Path::new(path);
        let entry = table.enclosing_spelled(p).map(MountRef::to_entry);
        let raw = mountinfo::mount_entry_in(p, body);
        assert_eq!(
            entry
                .as_ref()
                .map(|e| (&e.mount, &e.fstype, &e.majmin, &e.source)),
            raw.as_ref()
                .map(|e| (&e.mount, &e.fstype, &e.majmin, &e.source)),
            "entry parity for {path}"
        );
        assert_eq!(
            table
                .enclosing_spelled(p)
                .is_none_or(MountRef::modes_real),
            mountinfo::modes_are_real(p, body),
            "modes parity for {path}"
        );
        assert_eq!(
            table.is_remote(p),
            iomount::is_remote(p, body),
            "remote parity for {path}"
        );
        assert_eq!(
            table.mount_key(p).as_ref(),
            iomount::mount_key(p, body).as_path(),
            "mount_key parity for {path}"
        );
    }

    // Device lookup follows file order: line 3 (0:10 with rw,posix) wins over line 4 (0:10 with rw).
    let cifs_dev = parse_majmin("0:10").unwrap();
    assert_eq!(
        table.by_dev(cifs_dev).map(MountRef::modes_real),
        Some(true)
    );
    assert_eq!(
        mountinfo::modes_are_real_for_dev(cifs_dev, body),
        Some(true)
    );

    // Path lookup follows reverse file order on tie: line 4 (rw) wins over line 3 (rw,posix).
    assert_eq!(
        table
            .enclosing_spelled(Path::new("/home/pi/My Drive/nested/file"))
            .map(MountRef::modes_real),
        Some(false)
    );
}

#[test]
fn cached_mountinfo_parses_once_across_repeated_lookups() {
    let dir = crate::backend::testdir::TestDir::new("mount-table-parse-once");
    let path = dir.path().to_path_buf();
    let parses = std::thread::spawn(move || {
        mountinfo::test_reset();
        let body = iomount::mountinfo().unwrap();
        let table = iomount::mount_table().unwrap();
        for _ in 0..20 {
            let _ = iomount::mount_table().unwrap();
            let _ = iomount::call(&path, &body, "test", || 1).unwrap();
            let _ = iomount::call_in(&path, &table, "test", || 1).unwrap();
            let _ = mountinfo::mount_entry_in(&path, &body);
            let _ = mountinfo::modes_are_real(&path, &body);
            let _ = crate::backend::extclass::classify_in(&path, &body);
        }
        (mountinfo::test_reads(), test_parses())
    })
    .join()
    .unwrap();
    assert_eq!(
        parses,
        (1, 1),
        "one read and one parse across repeated lookups"
    );
}

#[test]
fn repeated_scroll_windows_read_and_parse_mountinfo_once() {
    use crate::backend::{
        aliases::Aliases, icons::Names, kind::Kinds, listing::Listing, meta::Meta, mime::Db, rows,
        thumbspec::Thumbnailers,
    };
    use std::os::unix::fs::MetadataExt;

    let dir = crate::backend::testdir::TestDir::new("mount-table-scroll-once");
    let file = dir.file("a.txt", "hello");
    let dev = std::fs::metadata(&file).unwrap().dev();
    let base = dir.path().to_path_buf();
    let counts = std::thread::spawn(move || {
        let mut listing = Listing::new();
        listing.push("a.txt", false);
        let metas = [Meta {
            ino: None,
            birth: None,
            size: 5,
            mtime: 1,
            mode: 0o100644,
            target_is_dir: false,
            target: String::new(),
            dev,
            watch: None,
        }];
        let mime = Db::from_str("");
        let icons = Names::from_str("");
        let aliases = Aliases::from_str("");
        let thumbs = Thumbnailers::from_entries(&[], &aliases);
        let mut kinds = Kinds::new();
        mountinfo::test_reset();
        for _ in 0..20 {
            let line = rows::rows_line(
                &base,
                &listing,
                &metas,
                rows::Window { start: 0, ms: 0.0 },
                rows::Services {
                    mime: &mime,
                    icons: &icons,
                    aliases: &aliases,
                    thumbs: &thumbs,
                    kinds: &mut kinds,
                },
            );
            assert!(line.contains(r#""n":"a.txt""#));
        }
        (mountinfo::test_reads(), test_parses())
    })
    .join()
    .unwrap();
    assert_eq!(
        counts,
        (1, 1),
        "20 scroll windows share one read and one parse"
    );
}

#[test]
fn thumb_batch_observes_mount_table_changes_between_rows() {
    use crate::backend::{
        state::{State, Tables},
        thumbcache::Cache,
        thumbreq::{identity::Options, thumb_rows},
        thumbs::Pool,
    };
    use std::io;

    let dir = crate::backend::testdir::TestDir::new("thumb-batch-mount-flip");
    dir.file("plain.txt", "no thumbnailer");
    dir.file("photo.jpg", "not decoded");
    let root = dir.path().to_path_buf();
    let local = "1 0 8:1 / / rw - ext4 /dev/a rw\n".to_string();
    let remote = format!("{local}2 1 0:45 / {} rw - nfs s:/x rw\n", root.display());
    let tb = Tables::load();
    let (events, _rx) = crate::backend::events::channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
    st.base = root.clone();
    st.listing.push("plain.txt", false);
    st.listing.push("photo.jpg", false);
    let (pool, cache) = (Pool::idle(), Cache::at(dir.join("cache")));
    struct FlipOnWrite {
        buf: Vec<u8>,
        remote: Option<String>,
        _guard: Option<iomount::BodyGuard>,
    }
    impl io::Write for FlipOnWrite {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.buf.extend_from_slice(data);
            if let Some(body) = self.remote.take() {
                self._guard = Some(iomount::test_hold_body(body));
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let _initial = iomount::test_hold_body(local);
    let _stuck = iomount::test_hold_stuck(root);
    let mut out = FlipOnWrite { buf: Vec::new(), remote: Some(remote), _guard: None };
    thumb_rows(
        &mut out,
        &[0, 1],
        &mut st,
        &tb,
        &pool,
        &cache,
        Options { cache_only: false, refresh: false, identity: None },
    );
    assert_eq!(pool.pending(), 0, "row 1 must see the newly mounted stuck NFS mount");
    assert_eq!(String::from_utf8(out.buf).unwrap().lines().count(), 2);
}
