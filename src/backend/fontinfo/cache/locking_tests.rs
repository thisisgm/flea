use super::*;
use std::cell::Cell;

#[test]
fn an_uninked_sheet_cannot_satisfy_an_inked_request() {
    let d = TestDir::new("font-cache-shape");
    let root = d.dir("cache");
    let work = d.dir("work");
    stage(&work, NATIVE_SAMPLES);
    publish_specimen(&root, TEST_KEY, &work, Batch::Sheet, &|| false).unwrap();
    let inks = std::array::from_fn(|_| String::from("#112233"));
    for (kind, hit) in [(Specimen::Sheet(None), true), (Specimen::Sheet(Some(inks)), false)] {
        let found = lookup(&root, TEST_KEY, &kind, &|| false, || Ok(Facts::default()));
        assert_eq!(found.unwrap().is_some(), hit);
    }
}

#[test]
fn a_batch_evicted_during_the_source_check_becomes_a_miss() {
    let d = TestDir::new("font-cache-during-verify");
    let root = d.dir("cache");
    let work = d.dir("work");
    stage(&work, NATIVE_SAMPLES);
    let files = publish_specimen(&root, TEST_KEY, &work, Batch::Sheet, &|| false).unwrap();
    let hit = lookup(&root, TEST_KEY, &Specimen::Sheet(None), &|| false, || {
        // No lock during remote reads. Make the selected set oldest and put the cache
        // over its byte budget, as a second viewer can do during a slow source check.
        let _lock = lock(&root, &|| false).unwrap();
        let now = SystemTime::now();
        for i in 0..3 {
            let batch = specimen_dir(&root, &format!("{i:032x}"), NATIVE_SAMPLES);
            fs::create_dir(&batch).unwrap();
            for path in samples(&batch, NATIVE_SAMPLES) {
                let mut file = File::create(path).unwrap();
                std::io::Write::write_all(&mut file, &PNG_SIGNATURE).unwrap();
                file.set_len(MAX_PNG_BYTES).unwrap();
            }
            open_dir(&batch)
                .unwrap()
                .set_modified(now + READER_GRACE)
                .unwrap();
        }
        prune_with_clock(&root, || now + READER_GRACE * 3, None);
        assert!(files.iter().all(|path| !path.exists()));
        Ok(Facts::default())
    })
    .unwrap();
    assert!(hit.is_none());
}

#[test]
fn cancellation_interrupts_lock_wait_and_is_rechecked_before_publication() {
    let d = TestDir::new("font-cache-cancel");
    let root = d.dir("cache");
    let work = d.dir("work");
    let drawn = stage(&work, SAMPLES);
    // While held, supersede after the first failed lock attempt. When free, supersede
    // immediately after acquisition. Neither case can leave files in the cache.
    for _held in [Some(lock(&root, &|| false).unwrap()), None] {
        for native in [true, false] {
            let checked = Cell::new(false);
            let stop = || checked.replace(true);
            let result = if native {
                publish_specimen(&root, TEST_KEY, &work, Batch::Sample, &stop)
            } else {
                publish_legacy(&root, TEST_KEY, &drawn, &stop)
            };
            assert_eq!(result.unwrap_err().to_string(), "cancelled");
            assert!(drawn.iter().all(|path| path.exists()));
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        }
    }
}

#[test]
fn pruning_gives_recent_readers_grace_only_below_the_hard_cap() {
    let d = TestDir::new("font-cache-reader-grace");
    let root = d.dir("cache");
    // Sparse placeholders keep this byte-quota test small. Pruning counts sizes,
    // and recognizes files by name and signature even if a render was interrupted.
    let set = |key, size| {
        let dir = specimen_dir(&root, &format!("{key:032x}"), NATIVE_SAMPLES);
        fs::create_dir(&dir).unwrap();
        for path in samples(&dir, NATIVE_SAMPLES) {
            fs::write(&path, PNG_SIGNATURE).unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_len(size)
                .unwrap();
        }
        dir
    };
    let old = set(0, MAX_PNG_BYTES);
    let recent = [set(1, MAX_PNG_BYTES), set(2, MAX_PNG_BYTES)];
    let now = SystemTime::now();
    File::open(&old)
        .unwrap()
        .set_modified(now - READER_GRACE * 10)
        .unwrap();
    for dir in &recent {
        File::open(dir).unwrap().set_modified(now).unwrap();
    }
    prune_with_clock(&root, || now, None);
    assert!(!old.exists());
    assert!(
        recent.iter().all(|path| path.is_dir()),
        "the cache is below the hard cap"
    );

    let third = set(3, MAX_PNG_BYTES);
    File::open(&third).unwrap().set_modified(now).unwrap();
    prune_with_clock(&root, || now, None);
    let surviving = recent
        .iter()
        .chain([&third])
        .filter(|path| path.is_dir())
        .count();
    assert!(surviving as u64 * NATIVE_SAMPLES as u64 * MAX_PNG_BYTES <= CACHE_MAX_BYTES);
    assert!(surviving > 0);
}
