use super::*;

#[test]
fn foreign_and_newer_preview_documents_survive_read_and_first_extract() {
    let d = TestDir::new("raw-preserve");
    let root = d.dir("cache");
    let source = raw_with(&d, "a.cr2", &jpeg(800, 600), None);
    let target = copy_path(&root, &source);
    for original in [
        "{\"foreign\":true}",
        "{\"schemaVersion\":999}",
        "unparsable",
    ] {
        std::fs::write(&target, original).unwrap();
        set_mtime(&target, 1);
        assert!(!fresh(
            &target,
            source.metadata().unwrap().modified().unwrap()
        ));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
        assert!(ensure_in(&root, &source).is_none());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    }
}

#[test]
fn a_symlink_planted_at_the_cache_path_is_preserved_and_never_written_through() {
    let d = TestDir::new("rawprev-link");
    let cache = d.join("cache");
    let src = raw_with(&d, "b.cr2", &jpeg(640, 480), None);
    set_mtime(&src, 1_700_000_000);
    let victim = d.file("victim.jpg", "keep me");
    set_mtime(&victim, 1_700_000_000);
    std::fs::create_dir(&cache).unwrap();
    std::os::unix::fs::symlink(&victim, copy_path(&cache, &src)).unwrap();
    assert!(ensure_in(&cache, &src).is_none());
    assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
    assert!(std::fs::symlink_metadata(copy_path(&cache, &src))
        .unwrap()
        .file_type()
        .is_symlink());
}

fn thread_syscr() -> u64 {
    let io = std::fs::read_to_string("/proc/thread-self/io").expect("per-thread I/O accounting is on");
    io.lines().find_map(|l| l.strip_prefix("syscr: ")).expect("syscr row").trim().parse().expect("count")
}

#[test]
fn publish_extracts_large_preview_in_few_reads() {
    let d = TestDir::new("rawprev-copy-reads");
    let cache = d.join("cache");
    let mut big = jpeg(1620, 1080);
    big.splice(big.len() - 2..big.len() - 2, vec![0x5Au8; 2_200_000]);
    let src = raw_with(&d, "large.dng", &big, None);
    let stamp = src.metadata().unwrap().modified().unwrap();
    let dst = copy_path(&cache, &src);
    let r0 = thread_syscr();
    assert!(publish(&cache, &dst, &src, stamp).is_some());
    let reads = thread_syscr() - r0;
    assert_eq!(std::fs::read(&dst).unwrap(), big);
    assert!(reads <= 20, "expected <= 20 read syscalls for 2.2 MiB preview, got {reads}");
}

#[test]
fn thumb_small_preview_keeps_orientation_quicklook_cache_and_sweeps_stale_temps() {
    let d = TestDir::new("rawprev-thumb-ql");
    let cache = d.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let (small, large) = (jpeg(320, 240), jpeg(1600, 1200));
    let mut t = Tb::new(true);
    let (so, lo) = (t.blob(&small), t.blob(&large));
    let sub = t.ifd(pair(lo, large.len()), 0);
    let mut entries = vec![(ex::ORIENTATION, Ev::T(3, 6)), (ex::SUB_IFD, Ev::T(4, sub))];
    entries.extend(pair(so, small.len()));
    let ifd0 = t.ifd(entries, 0);
    t.set_ifd0(ifd0);
    let src = write(&d, "turned.dng", &t.b);

    // A stale temp from a killed job is swept even when every file only extracts small temporary previews.
    let stale = d.file("cache/killed.999.0.tmp", "x");
    let publishes = AtomicU32::new(1);
    let bound = Bound { copies: 8, bytes: u64::MAX, now: later(), publishes: &publishes };
    for n in 1..=SCAN_EVERY {
        let temp_path = {
            let th = ensure_for_thumb_bounded(&cache, &src, 256, &bound).expect("thumb");
            let h = imagesize::header(th.path()).expect("valid jpeg");
            assert_eq!((h.width, h.height, h.orientation), (320, 240, 6));
            assert!(!copy_path(&cache, &src).exists(), "small thumb must not occupy Quick Look cache");
            th.path().to_path_buf()
        };
        assert!(!temp_path.exists(), "temporary preview removed on drop");
        assert_eq!(stale.exists(), n < SCAN_EVERY, "sweep at step {n}");
    }
    let ql = ensure_in(&cache, &src).expect("quicklook preview");
    assert_eq!((ql.width, ql.height, ql.orientation), (1600, 1200, 6));
    assert_eq!(ensure_for_thumb_in(&cache, &src, 256).expect("reused").path(), ql.file);
}
