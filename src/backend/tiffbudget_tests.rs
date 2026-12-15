use super::*;
use crate::backend::aliases::Aliases;
use crate::backend::testdir::TestDir;
use crate::backend::thumbcache::{Cache, Hit};
use crate::backend::thumbs::{run_one_in, Outcome};
use crate::backend::thumbspec::Thumbnailers;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const MTIME: i64 = 1787790423;
const MIB: u64 = 1024 * 1024;

// One directory entry: tag, type, count, and the value bytes as they sit in the value field.
type Entry = (u16, u16, u64, Vec<u8>);

fn num(little: bool, v: u64, width: usize) -> Vec<u8> {
    if little {
        v.to_le_bytes()[..width].to_vec()
    } else {
        v.to_be_bytes()[8 - width..].to_vec()
    }
}

fn short(little: bool, tag: u16, v: u64) -> Entry {
    (tag, SHORT, 1, num(little, v, 2))
}

fn long(little: bool, tag: u16, v: u64) -> Entry {
    (tag, LONG, 1, num(little, v, 4))
}

fn size(little: bool, w: u64, h: u64, samples: u64, bits: u64) -> Vec<Entry> {
    vec![
        long(little, TAG_WIDTH, w),
        long(little, TAG_HEIGHT, h),
        short(little, TAG_BITS, bits),
        short(little, TAG_SAMPLES, samples),
    ]
}

// Writes a sparse file of len bytes: the header at 0 and the first directory at ifd, so a tail directory costs no disk.
fn write_tiff(path: &Path, little: bool, big: bool, entries: &[Entry], ifd: u64, len: u64) {
    let order: &[u8] = if little { b"II" } else { b"MM" };
    let mut head = order.to_vec();
    let mut table = Vec::new();
    let (count_len, value_len) = if big { (8, 8) } else { (4, 4) };
    if big {
        head.extend(num(little, BIGTIFF_MAGIC, 2));
        head.extend(num(little, BIGTIFF_OFFSET_BYTES, 2));
        head.extend(num(little, BIGTIFF_RESERVED, 2));
        head.extend(num(little, ifd, 8));
        table.extend(num(little, entries.len() as u64, 8));
    } else {
        head.extend(num(little, CLASSIC_MAGIC, 2));
        head.extend(num(little, ifd, 4));
        table.extend(num(little, entries.len() as u64, 2));
    }
    for (tag, kind, count, value) in entries {
        table.extend(num(little, u64::from(*tag), 2));
        table.extend(num(little, u64::from(*kind), 2));
        table.extend(num(little, *count, count_len));
        let mut field = value.clone();
        field.resize(value_len, 0);
        table.extend(field);
    }
    let mut file = File::create(path).expect("fixture");
    file.set_len(len).expect("sparse length");
    file.write_all(&head).expect("header");
    file.seek(SeekFrom::Start(ifd)).expect("seek");
    file.write_all(&table).expect("directory");
}

fn fixture(d: &TestDir, name: &str, little: bool, big: bool, entries: &[Entry]) -> PathBuf {
    let path = d.join(name);
    write_tiff(&path, little, big, entries, 16, 4096);
    path
}

fn facts_of(path: &Path) -> Option<Facts> {
    facts(&mut File::open(path).expect("open"))
}

#[test]
fn an_in_budget_bigtiff_is_measured_and_admitted() {
    let d = TestDir::new("tiffbudget-small");
    for little in [true, false] {
        let path = fixture(&d, "small.tif", little, true, &size(little, 512, 512, 1, 8));
        let want = Facts {
            width: 512,
            height: 512,
            samples: 1,
            bits: 8,
        };
        assert_eq!(facts_of(&path), Some(want));
        assert!(!refused(&path));
    }
}

#[test]
fn a_two_gib_bigtiff_with_its_directory_at_the_tail_is_refused_in_both_orders() {
    let d = TestDir::new("tiffbudget-huge");
    let tail = u64::from(u32::MAX) + 4096;
    for little in [true, false] {
        let path = d.join("huge.tif");
        let entries = size(little, 65536, 32768, 1, 8);
        write_tiff(&path, little, true, &entries, tail, tail + 4096);
        let found = facts_of(&path).expect("facts");
        assert_eq!((found.width, found.height), (65536, 32768));
        assert!(refused(&path), "little={}", little);
    }
}

#[test]
fn classic_tiffs_are_refused_by_pixels_or_decoded_bytes_and_a_photo_passes() {
    let d = TestDir::new("tiffbudget-classic");
    for little in [true, false] {
        let make = |name, w, h, s, b| fixture(&d, name, little, false, &size(little, w, h, s, b));
        assert!(refused(&make("wide.tif", 40000, 40000, 4, 8)));
        // 100 megapixels is inside the pixel cap, but 16-bit RGBA decodes to 800 MB.
        assert!(refused(&make("deep.tif", 10000, 10000, 4, 16)));
        assert!(!refused(&make("photo.tif", 8000, 6000, 3, 8)));
        let mut padded = vec![(0xfe00, SHORT, 1, num(little, 0, 2)); 5000];
        padded.extend(size(little, 40000, 40000, 4, 8));
        let unsorted = d.join("unsorted.tif");
        write_tiff(&unsorted, little, false, &padded, 16, 128 * 1024);
        assert!(refused(&unsorted), "unsorted little={}", little);
        // A BigTIFF with >65,535 present directory entries is refused before any tags past the cap can dodge it.
        let over_cap = d.join("over-cap.tif");
        let len = 24 + (MAX_ENTRIES + 1) * BIGTIFF_ENTRY_LEN as u64;
        write_tiff(&over_cap, little, true, &[], 16, len);
        let mut f = File::options().write(true).open(&over_cap).expect("open");
        f.seek(SeekFrom::Start(16)).expect("seek");
        let over = num(little, MAX_ENTRIES + 1, 8);
        f.write_all(&over).expect("count");
        assert!(refused(&over_cap), "over-cap little={}", little);
    }
}

#[test]
fn bits_per_sample_arrays_are_read_inline_and_from_their_offset() {
    let d = TestDir::new("tiffbudget-bits");
    for little in [true, false] {
        // Three SHORTs do not fit a classic value field, so the array sits at offset 2048.
        let mut entries = size(little, 10000, 9500, 3, 8);
        entries[2] = (TAG_BITS, SHORT, 3, num(little, 2048, 4));
        let path = d.join("rgb16.tif");
        write_tiff(&path, little, false, &entries, 16, 4096);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open");
        file.seek(SeekFrom::Start(2048)).expect("seek");
        for _ in 0..3 {
            file.write_all(&num(little, 16, 2)).expect("bits");
        }
        assert_eq!(facts_of(&path).map(|f| f.bits), Some(16));
        assert!(refused(&path), "95 MP at 6 bytes a pixel is 570 MB");
        // Four SHORTs fit a BigTIFF value field.
        let mut inline = Vec::new();
        for bits in [8, 8, 8, 16] {
            inline.extend(num(little, bits, 2));
        }
        let mut entries = size(little, 100, 100, 4, 8);
        entries[2] = (TAG_BITS, SHORT, 4, inline);
        let path = fixture(&d, "inline.tif", little, true, &entries);
        assert_eq!(facts_of(&path).map(|f| f.bits), Some(16));
    }
}

#[test]
fn an_unreadable_bits_per_sample_array_falls_through_in_both_orders() {
    let d = TestDir::new("tiffbudget-bits-truncated");
    for little in [true, false] {
        for offset in [4096, u64::from(u32::MAX)] {
            // Three SHORTs sit out of line at an offset the 4096-byte file never reaches.
            let mut entries = size(little, 1024, 1024, 3, 8);
            entries[2] = (TAG_BITS, SHORT, 3, num(little, offset, 4));
            let path = fixture(&d, "cut.tif", little, false, &entries);
            assert!(facts_of(&path).is_none(), "offset={}", offset);
            assert!(!refused(&path), "the offset was read as a bit depth");
        }
    }
}

#[test]
fn the_pixel_cap_refuses_an_image_whose_decoded_bytes_fit() {
    let d = TestDir::new("tiffbudget-pixels");
    for little in [true, false] {
        for big in [true, false] {
            // 110 MP of 8-bit gray decodes to 110 MB, under MAX_DECODED, so only the pixel cap refuses it.
            let tall = fixture(
                &d,
                "tall.tif",
                little,
                big,
                &size(little, 11000, 10000, 1, 8),
            );
            let f = facts_of(&tall).expect("facts");
            let pixels = u128::from(f.width) * u128::from(f.height);
            assert!(pixels * u128::from(f.samples) <= MAX_DECODED);
            assert!(pixels > u128::from(MAX_PIXELS));
            assert!(refused(&tall), "little={} big={}", little, big);
            let cap = fixture(
                &d,
                "cap.tif",
                little,
                big,
                &size(little, 10000, 10000, 1, 8),
            );
            assert!(!refused(&cap), "little={} big={}", little, big);
        }
    }
}

#[test]
fn malformed_headers_fall_through_without_a_panic() {
    let d = TestDir::new("tiffbudget-bad");
    let plain = d.file("photo.jpg", "\u{ff}\u{d8} not a tiff");
    let short_head = d.file("short.tif", "II");
    let mut header = b"II".to_vec();
    header.extend(num(true, BIGTIFF_MAGIC, 2));
    header.extend(num(true, BIGTIFF_OFFSET_BYTES, 2));
    header.extend(num(true, BIGTIFF_RESERVED, 2));
    header.extend(num(true, 1 << 40, 8));
    let beyond = d.join("beyond.tif");
    std::fs::write(&beyond, &header).expect("write");
    header[4] = 4;
    let bad_offset_size = d.join("offsize.tif");
    std::fs::write(&bad_offset_size, &header).expect("write");
    for path in [&plain, &short_head, &beyond, &bad_offset_size] {
        assert!(facts_of(path).is_none(), "{:?}", path);
        assert!(!refused(path));
    }
    assert!(!refused(&d.join("missing.tif")));
    // A directory count of u64::MAX in a truncated file fails the on-disk presence check and falls through.
    let endless = d.join("endless.tif");
    write_tiff(&endless, true, true, &[], 16, 64);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .open(&endless)
        .expect("open");
    file.seek(SeekFrom::Start(16)).expect("seek");
    file.write_all(&u64::MAX.to_le_bytes()).expect("count");
    assert!(facts_of(&endless).is_none());
    assert!(!refused(&endless));
}

#[test]
fn zero_huge_and_misplaced_values_stay_bounded() {
    let d = TestDir::new("tiffbudget-values");
    let zero = fixture(&d, "zero.tif", true, true, &size(true, 0, 32768, 1, 8));
    assert!(!refused(&zero));
    let max = [
        (TAG_WIDTH, LONG8, 1, num(true, u64::MAX, 8)),
        (TAG_HEIGHT, LONG8, 1, num(true, u64::MAX, 8)),
        (TAG_SAMPLES, LONG8, 1, num(true, u64::MAX, 8)),
        (TAG_BITS, LONG8, 1, num(true, u64::MAX, 8)),
    ];
    let max = fixture(&d, "max.tif", true, true, &max);
    assert!(refused(&max));
    // A LONG8 cannot fit a classic value field, so the entry is skipped and the width is missing.
    let mut entries = size(true, 512, 512, 1, 8);
    entries[0] = (TAG_WIDTH, LONG8, 1, num(true, 512, 4));
    let misplaced = fixture(&d, "misplaced.tif", true, false, &entries);
    assert!(facts_of(&misplaced).is_none());
    assert!(!refused(&misplaced));
}

// Sample input, /proc/<pid>/cmdline of the stub helper: the program and its one argument, NUL terminated.
fn stub_running(seconds: &str) -> bool {
    let want = format!("/usr/bin/sleep\0{}\0", seconds);
    std::fs::read_dir("/proc").is_ok_and(|procs| {
        procs
            .flatten()
            .any(|p| std::fs::read(p.path().join("cmdline")).is_ok_and(|c| c == want.as_bytes()))
    })
}

fn tables_at(d: &TestDir, entries: &[(String, String)]) -> Tables {
    let aliases = Arc::new(Aliases::load());
    let specs = Arc::new(Thumbnailers::from_entries(entries, &aliases));
    Tables {
        aliases,
        specs,
        cache: Cache::at(d.dir("cache")),
        worker: None,
    }
}

fn job_for(path: &Path, mime: &str) -> Job {
    Job {
        replies: None,
        path: path.to_path_buf(),
        mtime: MTIME,
        trash_identity: None,
        mime: mime.to_string(),
        trace: None,
    }
}

// Runs one image/tiff job through a stub helper and answers the outcome, whether the stub ever ran, and the cache.
fn run_stub(d: &TestDir, path: &Path, slot: u32) -> (Outcome, bool, Cache, Arc<Thumbnailers>) {
    let seconds = format!("1.{}{}", std::process::id(), slot);
    let body = format!(
        "[Thumbnailer Entry]\nTryExec=/usr/bin/sleep\nExec=/usr/bin/sleep {}\nMimeType=image/tiff;\n",
        seconds
    );
    let tables = tables_at(d, &[("stub.thumbnailer".to_string(), body)]);
    let specs = Arc::clone(&tables.specs);
    let cache_root = d.join("cache");
    let mut job = job_for(path, "image/tiff");
    let raw = d.join("raw");
    let run = std::thread::spawn(move || run_one_in(&tables, &mut job, &raw));
    let mut seen = false;
    while !run.is_finished() {
        seen |= stub_running(&seconds);
        std::thread::sleep(Duration::from_millis(2));
    }
    let outcome = run.join().expect("job thread");
    (outcome, seen, Cache::at(cache_root), specs)
}

#[test]
fn an_over_budget_bigtiff_never_spawns_its_helper_and_is_marked_failed() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = TestDir::new("tiffbudget-stub-huge");
    let path = d.join("huge.tif");
    write_tiff(
        &path,
        true,
        true,
        &size(true, 65536, 32768, 1, 8),
        3 * MIB - 4096,
        3 * MIB,
    );
    let (outcome, seen, cache, specs) = run_stub(&d, &path, 1);
    assert!(!seen, "the stub helper was spawned for a 2 GiB BigTIFF");
    assert!(matches!(outcome, Outcome::Failed));
    assert!(
        matches!(cache.lookup(&path, MTIME, specs.fingerprint()), Hit::Failed),
        "the refusal is recorded so the next listing does not probe again"
    );
}

#[test]
fn an_in_budget_bigtiff_still_reaches_its_helper() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = TestDir::new("tiffbudget-stub-small");
    let path = fixture(&d, "small.tif", true, true, &size(true, 512, 512, 1, 8));
    let (_, seen, _, _) = run_stub(&d, &path, 2);
    assert!(seen, "the stub helper never ran for a 512 x 512 BigTIFF");
}

#[test]
fn only_image_types_are_read_for_the_budget() {
    let d = TestDir::new("tiffbudget-mime");
    let path = d.join("huge.gif");
    write_tiff(&path, true, true, &size(true, 65536, 32768, 1, 8), 16, 4096);
    let tables = tables_at(&d, &[]);
    let (cache, table) = (&tables.cache, tables.specs.fingerprint());
    let hit = || cache.lookup(&path, MTIME, table);
    for mime in ["video/mp4", "application/pdf", "audio/mpeg", "text/plain"] {
        assert!(!image_mime(&tables, mime), "{}", mime);
        assert!(
            admit(&tables, &job_for(&path, mime)),
            "{} was read as a TIFF",
            mime
        );
    }
    assert!(matches!(hit(), Hit::Miss));
    for mime in [
        "image/tiff",
        "image/x-adobe-dng",
        "image/x-phaseone-iiq",
        "image/gif",
        "image/bmp",
        "image/avif",
    ] {
        assert!(image_mime(&tables, mime), "{}", mime);
    }
    assert!(!admit(&tables, &job_for(&path, "image/gif")));
    assert!(matches!(hit(), Hit::Failed));
}
