use super::*;
use crate::backend::archivework::Work;
use crate::backend::testdir::TestDir;
use crate::backend::thumbcache::png_text;

const FIXTURE_MTIME: i64 = 1787790423;

#[test]
fn the_crc_matches_the_standard_vector() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

// png_text stops at its first match, so this walks to the end and answers what a last-match reader would see.
fn last_text(bytes: &[u8], key: &str) -> Option<String> {
    let mut at = PNG_SIGNATURE_BYTES;
    let mut found = None;
    while at + CHUNK_HEADER_BYTES <= bytes.len() {
        let len =
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        let end = at + CHUNK_HEADER_BYTES + len;
        if end + CHUNK_CRC_BYTES > bytes.len() {
            break;
        }
        let payload = &bytes[at + CHUNK_HEADER_BYTES..end];
        if &bytes[at + CHUNK_LENGTH_BYTES..at + CHUNK_HEADER_BYTES] == b"tEXt"
            && has_key(payload, &[key])
        {
            let nul = payload.iter().position(|b| *b == 0).unwrap();
            found = String::from_utf8(payload[nul + 1..].to_vec()).ok();
        }
        at = end + CHUNK_CRC_BYTES;
    }
    found
}

// A byte search rather than a chunk walk, because the question is whether the key appears twice anywhere in the file.
fn occurrences(bytes: &[u8], needle: &str) -> usize {
    bytes
        .windows(needle.len())
        .filter(|w| *w == needle.as_bytes())
        .count()
}

#[test]
fn a_stamp_leaves_exactly_one_of_each_key_it_owns() {
    let dir = TestDir::new("restamp");
    let p = dir.join("theirs.png");
    // What ffmpegthumbnailer actually writes on this box: its own Thumb::URI and Thumb::MTime, plus keys nobody else owns.
    let theirs = insert_after_ihdr(
        &ONE_PIXEL,
        &[
            text_chunk("Thumb::URI", "/theirs/clip.mp4"),
            text_chunk("Thumb::MTime", "1"),
            text_chunk("Thumb::Movie", "clip"),
        ],
    )
    .unwrap();
    std::fs::write(&p, &theirs).unwrap();
    stamp(&p, "file:///ours.mp4", FIXTURE_MTIME).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(
        occurrences(&bytes, "Thumb::URI"),
        1,
        "two Thumb::URI survived one stamp"
    );
    assert_eq!(occurrences(&bytes, "Thumb::MTime"), 1);
    assert_eq!(occurrences(&bytes, "Software"), 1);
    assert_eq!(occurrences(&bytes, "/theirs/clip.mp4"), 0);
    // A first-match reader and a last-match reader must agree, which is the whole point of there being one chunk.
    assert_eq!(
        png_text(&bytes, "Thumb::URI"),
        Some("file:///ours.mp4".to_string())
    );
    assert_eq!(
        last_text(&bytes, "Thumb::URI"),
        Some("file:///ours.mp4".to_string())
    );
    assert_eq!(
        last_text(&bytes, "Thumb::MTime"),
        Some(FIXTURE_MTIME.to_string())
    );
    // A key this application does not own is left exactly where the thumbnailer put it.
    assert_eq!(png_text(&bytes, "Thumb::Movie"), Some("clip".to_string()));
}

#[test]
fn the_sweep_takes_this_process_temps_and_leaves_everything_else() {
    let dir = TestDir::new("sweep");
    let mine = exclusive_temp(dir.path()).unwrap();
    // A published entry, another process's in-flight temp, and another application's dotfile must all survive.
    let published = dir.join("d41d8cd98f00b204e9800998ecf8427e.png");
    let other_pid = dir.join(".flea-1-0011223344556677.png");
    let other_app = dir.join(".gnome-thumbnail-factory.png");
    for p in [&published, &other_pid, &other_app] {
        std::fs::write(p, b"").unwrap();
    }
    dir.assert_contains(dir.path());
    sweep_own_temps(dir.path());
    let gone = !mine.exists();
    let kept = published.exists() && other_pid.exists() && other_app.exists();
    assert!(gone, "the sweep left this process's own temp behind");
    assert!(kept, "the sweep removed a file it did not create");
}

#[test]
fn the_sweep_takes_an_abandoned_icon_work_folder_of_this_process_only() {
    let dir = TestDir::new("sweep-work");
    // A killed worker never runs the Work drop, so the folder is forgotten rather than dropped.
    let work = Work::new(dir.path(), WORK_TAG).unwrap();
    let mine = work.dir.clone();
    std::fs::write(mine.join("list.txt"), b"x").unwrap();
    std::mem::forget(work);
    let other_pid = dir.join(".flea-work-appicon-1-0");
    let other_tag = dir.join(&format!("{}archive-{}-0", WORK_PREFIX, std::process::id()));
    for p in [&other_pid, &other_tag] {
        std::fs::create_dir(p).unwrap();
    }
    sweep_own_temps(dir.path());
    assert!(
        !mine.exists(),
        "the sweep left this process's abandoned work folder behind"
    );
    assert!(
        other_pid.exists() && other_tag.exists(),
        "the sweep removed a folder it did not create"
    );
}

#[test]
fn a_stamped_png_reads_back_through_the_cache_parser() {
    let dir = TestDir::new("thumbwrite");
    let p = dir.join("m.png");
    write_marker(&p, "file:///tmp/a%20b.jpg", FIXTURE_MTIME, Some("table-a")).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    assert_eq!(
        png_text(&bytes, "Thumb::URI"),
        Some("file:///tmp/a%20b.jpg".to_string())
    );
    assert_eq!(
        png_text(&bytes, "Thumb::MTime"),
        Some(FIXTURE_MTIME.to_string())
    );
    assert_eq!(png_text(&bytes, "Software"), Some(SOFTWARE.to_string()));
    assert_eq!(png_text(&bytes, TABLE_KEY), Some("table-a".to_string()));
}

// Loop 5: a child's output is untrusted, so one too big for a thumbnail or swapped for a link is never read into memory.
#[test]
fn an_oversized_or_swapped_output_is_refused() {
    let dir = TestDir::new("thumbwrite-bound");
    let (big, link) = (dir.join("big.png"), dir.join("link.png"));
    std::fs::write(&big, ONE_PIXEL).unwrap();
    stamp(&big, "file:///a", FIXTURE_MTIME).expect("a real thumbnail is stamped");
    std::os::unix::fs::symlink(&big, &link).unwrap();
    assert!(stamp(&link, "file:///a", FIXTURE_MTIME).is_err());
    std::fs::File::options()
        .write(true)
        .open(&big)
        .unwrap()
        .set_len(MAX_PNG_BYTES as u64 + 1)
        .unwrap();
    assert!(stamp(&big, "file:///a", FIXTURE_MTIME)
        .is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidData));
}

#[test]
fn a_png_held_in_memory_is_stamped_before_its_one_write() {
    use crate::backend::thumbwrite::memory::Memory;
    use std::io::Write;
    let dir = TestDir::new("thumbwrite-memory");
    let temp = exclusive_temp(dir.path()).unwrap();
    let memory = Memory::new().unwrap();
    // A worker that died part way leaves its bytes behind, and the next one starts over.
    memory.file().write_all(b"partial").unwrap();
    memory.file().set_len(0).unwrap();
    std::io::Seek::rewind(&mut memory.file()).unwrap();
    memory.file().write_all(&ONE_PIXEL).unwrap();
    assert_eq!(
        std::fs::metadata(&temp).unwrap().len(),
        0,
        "nothing reaches the disk yet"
    );
    let png = memory.into_png(MAX_PNG_BYTES).unwrap();
    assert_eq!(png, ONE_PIXEL);
    write_stamped_png(&temp, &png, "file:///clip.mp4", FIXTURE_MTIME).unwrap();
    let by_memory = std::fs::read(&temp).unwrap();
    assert_eq!(
        png_text(&by_memory, "Thumb::URI").as_deref(),
        Some("file:///clip.mp4")
    );
    let on_disk = dir.join("disk.png");
    std::fs::write(&on_disk, ONE_PIXEL).unwrap();
    stamp(&on_disk, "file:///clip.mp4", FIXTURE_MTIME).unwrap();
    assert_eq!(
        by_memory,
        std::fs::read(&on_disk).unwrap(),
        "both routes publish the same bytes"
    );
}

#[test]
fn a_png_in_memory_past_the_limit_is_refused() {
    let memory = crate::backend::thumbwrite::memory::Memory::new().unwrap();
    memory.file().set_len(MAX_PNG_BYTES as u64 + 1).unwrap();
    assert!(memory
        .into_png(MAX_PNG_BYTES)
        .is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidData));
}
