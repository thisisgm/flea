use super::images::check_native_png;
use super::*;
use crate::backend::archivework::WORK_PREFIX;
use crate::backend::testdir::TestDir;
use flea::ui_logic_doc_preview::font::SPECIMEN_LINES as NATIVE_SAMPLES;

#[path = "cache/locking_tests.rs"]
mod locking;

const TEST_KEY: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn a_recent_flat_fallback_hit_survives_pruning() {
    let d = TestDir::new("font-flat-hit");
    let root = d.dir("cache");
    let old = SystemTime::now() - READER_GRACE * 3;
    let png = native_png();
    for i in 0..SAMPLES {
        write_flat(&entry(&root, TEST_KEY, i), &png, old - READER_GRACE);
    }
    for i in 0..CACHE_MAX_FILES - SAMPLES {
        write_flat(&entry(&root, &format!("{i:032x}"), 0), &PNG_SIGNATURE, old);
    }
    let (_, hit) = lookup(&root, TEST_KEY, &Specimen::Sheet(None), &|| false, || {
        Ok(Facts::default())
    })
    .unwrap()
    .expect("flat fallback hit");
    let other = entry(&root, &format!("{CACHE_MAX_FILES:032x}"), 0);
    fs::write(other, &png).unwrap();
    prune(&root);
    assert_eq!(hit.len(), SAMPLES);
    for path in hit {
        assert_eq!(fs::read(path).expect("recent fallback PNG was evicted"), png);
    }
}

#[test]
fn reused_flat_fallback_pngs_survive_the_next_publication() {
    let d = TestDir::new("font-flat-publication");
    let root = d.dir("cache");
    let png = native_png();
    let drawn = stage(&d.dir("first"), SAMPLES);
    let other = stage(&d.dir("second"), SAMPLES);
    let old = SystemTime::now() - READER_GRACE * 3;
    for i in 0..SAMPLES - 1 {
        write_flat(&entry(&root, TEST_KEY, i), &png, old - READER_GRACE);
    }
    let fill = |first, count| {
        for i in first..first + count {
            write_flat(&entry(&root, &format!("{i:032x}"), 0), &PNG_SIGNATURE, old);
        }
    };
    fill(0, CACHE_MAX_FILES - (SAMPLES - 1));

    let files = publish_legacy(&root, TEST_KEY, &drawn, &|| false).unwrap();
    assert_eq!(fs::read_dir(&root).unwrap().count(), CACHE_KEEP_FILES);
    assert!(drawn[..SAMPLES - 1].iter().all(|path| path.exists()));
    assert!(!drawn[SAMPLES - 1].exists());

    // Restore quota pressure before another publisher can run ahead of the reader.
    fill(CACHE_MAX_FILES, CACHE_MAX_FILES - CACHE_KEEP_FILES);
    std::thread::scope(|scope| {
        scope
            .spawn(|| publish_legacy(&root, &format!("{:032x}", usize::MAX), &other, &|| false))
            .join()
            .unwrap()
            .unwrap();
    });
    assert_eq!(fs::read_dir(&root).unwrap().count(), CACHE_KEEP_FILES);
    assert_eq!(files.len(), SAMPLES);
    for path in files {
        assert_eq!(fs::read(path).expect("reused fallback PNG was evicted"), png);
    }
}

#[test]
fn flat_reader_grace_never_overrides_the_hard_cap() {
    let d = TestDir::new("font-flat-cap");
    let root = d.dir("cache");
    let now = SystemTime::now();
    for i in 0..=CACHE_MAX_FILES {
        write_flat(&entry(&root, &format!("{i:032x}"), 0), &PNG_SIGNATURE, now);
    }
    prune_with_clock(&root, || now, None);
    assert_eq!(fs::read_dir(root).unwrap().count(), CACHE_MAX_FILES);
}

fn write_flat(path: &Path, png: &[u8], when: SystemTime) {
    fs::write(path, png).unwrap();
    File::open(path).unwrap().set_modified(when).unwrap();
}

fn native_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[0, 0, 0, 0, 20, 20, 20, 240, 0, 0, 0, 0, 20, 20, 20, 30])
        .unwrap();
    writer.finish().unwrap();
    bytes
}

fn stage(dir: &Path, count: usize) -> Vec<PathBuf> {
    let png = native_png();
    let files = samples(dir, count);
    for path in &files {
        fs::write(path, &png).unwrap();
    }
    files
}

// Offset of the first body chunk: signature (8), chunk framing (12), IHDR payload (13).
const IDAT: usize = 33;

fn append_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let typed = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = flea::inflate::crc32(&out[typed..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

#[test]
fn the_oldest_entries_go_first_and_only_ours_are_touched() {
    let d = TestDir::new("fontprune");
    let root = d.dir("cache");
    let name = |n: usize| format!("{:032x}-{}.png", n, n % 3);
    let now = SystemTime::now();
    for n in 0..CACHE_MAX_FILES + 5 {
        let when = now - Duration::from_secs((CACHE_MAX_FILES + 5 - n) as u64);
        write_flat(&root.join(name(n)), &PNG_SIGNATURE, when);
    }
    d.file("cache/notes.txt", "mine");
    d.file(
        "cache/0123456789abcdef0123456789abcdef-7.png",
        "not ours: the index is 0 to 2 only",
    );
    prune(&root);
    let left: Vec<String> = std::fs::read_dir(&root)
        .expect("root")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let ours = left
        .iter()
        .filter(|n| n.as_str() != "notes.txt" && !n.starts_with("0123456789abcdef"))
        .count();
    assert_eq!(ours, CACHE_KEEP_FILES, "the cache trims to its keep mark");
    assert!(
        root.join(name(CACHE_MAX_FILES + 4)).exists(),
        "the newest stays"
    );
    assert!(!root.join(name(0)).exists(), "the oldest goes");
    assert!(root.join("notes.txt").exists());
    assert!(root.join("0123456789abcdef0123456789abcdef-7.png").exists());
}

#[test]
fn a_stale_work_folder_of_a_killed_run_goes_and_a_fresh_one_stays() {
    let d = TestDir::new("fontstale");
    let root = d.dir("cache");
    let stale = root.join(format!("{}{}-1-1", WORK_PREFIX, WORK_TAG));
    let fresh = root.join(format!("{}{}-1-2", WORK_PREFIX, WORK_TAG));
    let other = root.join(format!("{}arc-1-3", WORK_PREFIX));
    for dir in [&stale, &fresh, &other] {
        std::fs::create_dir(dir).expect("dir");
    }
    let old = SystemTime::now() - STALE_WORK - Duration::from_secs(60);
    std::fs::File::open(&stale)
        .expect("open")
        .set_modified(old)
        .expect("age");
    std::fs::File::open(&other)
        .expect("open")
        .set_modified(old)
        .expect("age");
    prune(&root);
    assert!(!stale.exists());
    assert!(fresh.exists());
    assert!(other.exists(), "another job's folder is not ours to reap");
}

#[test]
fn a_name_with_a_multibyte_char_across_the_hex_digits_is_left_alone_without_a_panic() {
    let d = TestDir::new("fontutf8");
    let root = d.dir("cache");
    let odd = format!("{}\u{e9}x.png", "a".repeat(31));
    assert_eq!(
        odd.len(),
        KEY_HEX_LEN + 2 + LOOK_SUFFIX.len(),
        "the name is exactly a look's length"
    );
    d.file(&format!("cache/{}", odd), "mine");
    prune(&root);
    assert!(root.join(&odd).exists());
}

#[test]
fn the_name_matcher_accepts_exactly_what_entry_writes_for_each_sample() {
    let key = "0123456789abcdef0123456789abcdef";
    for i in 0..SAMPLES {
        assert!(
            is_look_name(
                entry(Path::new("/c"), key, i)
                    .file_name()
                    .expect("name")
                    .as_bytes()
            ),
            "sample {}",
            i
        );
    }
    assert!(
        !is_look_name(
            entry(Path::new("/c"), key, SAMPLES)
                .file_name()
                .expect("name")
                .as_bytes()
        ),
        "one past the samples is not ours"
    );
}

#[test]
fn native_pruning_enforces_the_byte_cap_and_removes_entire_sets() {
    let d = TestDir::new("native-font-prune");
    let root = d.dir("cache");
    let now = SystemTime::now();
    let mut sets = Vec::new();
    for (i, count) in [SAMPLES, NATIVE_SAMPLES, INKED_SHEET_FILES]
        .into_iter()
        .enumerate()
    {
        let dir = specimen_dir(&root, &format!("{i:032x}"), count);
        fs::create_dir(&dir).unwrap();
        for path in samples(&dir, count) {
            fs::write(&path, PNG_SIGNATURE).unwrap();
            File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_len(MAX_PNG_BYTES)
                .unwrap();
        }
        File::open(&dir)
            .unwrap()
            .set_modified(now - Duration::from_secs(3 - i as u64))
            .unwrap();
        sets.push(dir);
    }
    let foreign = root.join(format!("{:032x}-6.specimen", 4));
    fs::create_dir(&foreign).unwrap();
    fs::write(foreign.join("0.png"), "a foreign file").unwrap();
    File::open(&foreign)
        .unwrap()
        .set_modified(now - Duration::from_secs(4))
        .unwrap();
    prune(&root);
    assert!(!sets[0].exists());
    assert!(!sets[1].exists());
    assert_eq!(fs::read_dir(&sets[2]).unwrap().count(), INKED_SHEET_FILES);
    assert!(foreign.join("0.png").exists());
}

#[test]
fn a_foreign_document_inside_a_specimen_directory_survives_repair() {
    let d = TestDir::new("native-font-cache-foreign");
    let root = d.dir("cache");
    let key = "0123456789abcdef0123456789abcdef";
    let dir = specimen_dir(&root, key, SAMPLES);
    fs::create_dir(&dir).unwrap();
    let foreign = dir.join("0.png");
    fs::write(&foreign, "a foreign file").unwrap();
    let work = d.dir("work");
    for path in samples(&work, SAMPLES) {
        fs::write(path, native_png()).unwrap();
    }
    assert!(publish_specimen(&root, key, &work, Batch::Sample, &|| false).is_err());
    assert_eq!(fs::read_to_string(foreign).unwrap(), "a foreign file");
    assert!(cached_specimen(&root, key, Batch::Sample).is_none());
}

#[test]
fn native_validation_checks_crc_and_chunk_framing_without_inflating() {
    let valid = native_png();
    assert!(check_native_png(&valid).is_some());
    assert_eq!(&valid[IDAT + 4..IDAT + 8], b"IDAT");
    let idat_len = u32::from_be_bytes(valid[IDAT..IDAT + 4].try_into().unwrap()) as usize;
    let data = &valid[IDAT + 8..IDAT + 8 + idat_len];
    let end = &valid[IDAT + 12 + idat_len..];
    assert_eq!(&end[4..8], b"IEND");

    let mut split = valid[..IDAT].to_vec();
    append_chunk(&mut split, b"IDAT", &data[..2]);
    append_chunk(&mut split, b"IDAT", &data[2..]);
    split.extend_from_slice(end);
    assert!(check_native_png(&split).is_some());

    for (offset, name) in [
        (29, "IHDR CRC"),
        (IDAT + 8, "IDAT body"),
        (valid.len() - 1, "IEND CRC"),
    ] {
        let mut bad = valid.clone();
        bad[offset] ^= 1;
        assert!(check_native_png(&bad).is_none(), "{name}");
    }
    let mut oversized = valid.clone();
    oversized[IDAT..IDAT + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    let mut no_body = valid[..IDAT].to_vec();
    no_body.extend_from_slice(end);
    let mut empty_body = valid[..IDAT].to_vec();
    append_chunk(&mut empty_body, b"IDAT", &[]);
    empty_body.extend_from_slice(end);
    let mut short_body = valid[..IDAT].to_vec();
    append_chunk(&mut short_body, b"IDAT", &[0x78]);
    short_body.extend_from_slice(end);
    let mut trailing = valid.clone();
    trailing.push(0);
    for bad in [
        oversized.as_slice(),
        no_body.as_slice(),
        empty_body.as_slice(),
        short_body.as_slice(),
        &valid[..valid.len() - 12],
        &valid[..valid.len() - 1],
        trailing.as_slice(),
    ] {
        assert!(check_native_png(bad).is_none());
    }
    let mut large_image = PNG_SIGNATURE.to_vec();
    let mut header = valid[16..29].to_vec();
    header[..4].copy_from_slice(&8192u32.to_be_bytes());
    header[4..8].copy_from_slice(&1400u32.to_be_bytes());
    append_chunk(&mut large_image, b"IHDR", &header);
    large_image.extend_from_slice(&valid[IDAT..]);
    assert!(
        check_native_png(&large_image).is_none(),
        "pixel cap still applies with correct CRC"
    );
}

#[test]
fn a_damaged_native_idat_is_neither_a_hit_nor_publishable_and_can_be_repaired() {
    for batch in [Batch::Sample, Batch::Sheet, Batch::InkedSheet] {
        check_repair(batch);
    }
}

fn check_repair(batch: Batch) {
    let count = batch.count();
    let d = TestDir::new("font-cache-crc");
    let root = d.dir("cache");
    let valid = native_png();
    let first = d.dir("first");
    for path in samples(&first, count) {
        fs::write(path, &valid).unwrap();
    }
    let cached = publish_specimen(&root, TEST_KEY, &first, batch, &|| false).unwrap();
    let original = SystemTime::now() - READER_GRACE * 10;
    let dir = cached[0].parent().unwrap();
    File::open(dir).unwrap().set_modified(original).unwrap();
    assert_eq!(
        cached_specimen(&root, TEST_KEY, batch),
        Some(cached.clone())
    );
    assert!(dir.metadata().unwrap().modified().unwrap() > original);

    let mut broken = valid.clone();
    broken[IDAT + 8] ^= 1;
    let middle = count / 2;
    fs::write(&cached[middle], &broken).unwrap();
    assert!(cached_specimen(&root, TEST_KEY, batch).is_none());
    assert!(
        is_png(&cached[middle]),
        "legacy validation still checks only signature and size"
    );

    let staged = d.dir("second");
    let staged_paths = samples(&staged, count);
    for path in &staged_paths {
        fs::write(path, &valid).unwrap();
    }
    fs::write(&staged_paths[middle], &broken).unwrap();
    assert!(publish_specimen(&root, TEST_KEY, &staged, batch, &|| false).is_err());
    assert!(cached_specimen(&root, TEST_KEY, batch).is_none());

    fs::write(&staged_paths[middle], &valid).unwrap();
    assert_eq!(
        publish_specimen(&root, TEST_KEY, &staged, batch, &|| false).unwrap(),
        cached
    );
    assert_eq!(cached_specimen(&root, TEST_KEY, batch), Some(cached));
}
