//! Refresh recovery: bypasses Hit::Ready to regenerate corrupt cached PNGs while respecting cacheOnly and fail markers.
use super::*;
use crate::backend::{
    listing::Listing,
    thumbcache::{png_text, uri_for, Hit},
    thumbs::{Outcome, Pool},
    thumbspec::Thumbnailers,
    thumbwrite,
};
use std::os::unix::fs::MetadataExt;
use std::sync::mpsc::channel;
use std::time::Duration;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    crc ^ 0xFFFF_FFFF
}

// Walks every PNG chunk from the signature to IEND and checks each chunk's CRC-32; returns the IDAT bytes when complete.
fn valid_png_idat(bytes: &[u8]) -> Option<Vec<u8>> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < SIG.len() || bytes[..SIG.len()] != SIG {
        return None;
    }
    let mut at = SIG.len();
    let mut idat = Vec::new();
    let mut saw_ihdr = false;
    while at + 12 <= bytes.len() {
        let len =
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        let kind = &bytes[at + 4..at + 8];
        let end = at.checked_add(8)?.checked_add(len)?;
        let crc_end = end.checked_add(4)?;
        if crc_end > bytes.len() {
            return None;
        }
        let want = u32::from_be_bytes([bytes[end], bytes[end + 1], bytes[end + 2], bytes[end + 3]]);
        if crc32(&bytes[at + 4..end]) != want {
            return None;
        }
        match kind {
            b"IHDR" => saw_ihdr = true,
            b"IDAT" => idat.extend_from_slice(&bytes[at + 8..end]),
            b"IEND" => {
                return (saw_ihdr && !idat.is_empty() && crc_end == bytes.len()).then_some(idat)
            }
            _ => {}
        }
        at = crc_end;
    }
    None
}

// Truncates a valid PNG inside its first IDAT chunk, keeping IHDR and any preceding Thumb::MTime tEXt chunk intact.
fn truncate_after_mtime_into_idat(bytes: &[u8]) -> Vec<u8> {
    let mut at = 8usize;
    while at + 12 <= bytes.len() {
        let len =
            u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        if &bytes[at + 4..at + 8] == b"IDAT" {
            let cut = (at + 8 + (len / 2).max(1)).min(bytes.len());
            return bytes[..cut].to_vec();
        }
        at += 12 + len;
    }
    panic!("fixture PNG must carry an IDAT chunk");
}

fn png_loop(tag: &str, exec: &str) -> (Loop, std::sync::mpsc::Receiver<Done>) {
    let mut l = Loop::new(tag);
    let specs = Arc::new(Thumbnailers::from_entries(
        &[(
            "png.thumbnailer".into(),
            format!(
                "[Thumbnailer Entry]\nTryExec={exec}\nExec={exec} %i %o\nMimeType=image/png;\n"
            ),
        )],
        &l.tb.aliases,
    ));
    l.tb.thumbs = Arc::clone(&specs).into();
    let (tx, rx) = channel();
    l.pool = Pool::new(
        1,
        tx,
        l.dir.join("thumbs"),
        Arc::clone(&l.tb.aliases),
        specs,
    );
    l.st.generation = 1;
    l.st.base = l.dir.path().to_path_buf();
    (l, rx)
}

fn thumbed_file(line: &str) -> String {
    let doc = crate::jsondoc::parse(line.trim()).expect("thumbed reply JSON");
    assert_eq!(
        doc.get("t").and_then(crate::jsondoc::Json::as_str),
        Some("thumbed")
    );
    doc.get("file")
        .and_then(crate::jsondoc::Json::as_str)
        .expect("file string")
        .to_owned()
}

#[test]
fn refresh_bypasses_ready_cache_for_windowed_and_unwindowed_rows() {
    let mut l = fixture("thumb-refresh-idle");
    let path = l.dir.join("old.jpg");
    let mtime = path.metadata().unwrap().mtime();
    let uri = uri_for(&path);
    let cached = l.cache.large_path(&uri);
    std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
    thumbwrite::write_marker(&cached, &uri, mtime, None).unwrap();

    for windowed in [true, false] {
        l.st.window_meta.clear();
        if windowed {
            l.st.window_meta.insert(0, (0o100644, mtime, false));
        }
        assert!(l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false}"#) == Control::Continue);
        assert_eq!(thumbed_file(&l.said()), cached.to_string_lossy());
        assert_eq!(l.st.outstanding, 0);

        assert!(
            l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#)
                == Control::Continue
        );
        assert!(
            l.said().is_empty(),
            "refresh must queue instead of serving cached"
        );
        assert_eq!(l.st.outstanding, 1);
        assert_eq!(l.pool.pending(), 1);
        crate::backend::thumbreq::cancel_all(&mut l.st, &l.pool);
        assert_eq!(l.st.outstanding, 0);
    }
}

#[test]
fn refresh_under_cache_only_and_recorded_failure_never_queues() {
    let mut l = fixture("thumb-refresh-guards");
    let path = l.dir.join("old.jpg");
    let mtime = path.metadata().unwrap().mtime();
    l.st.window_meta.insert(0, (0o100644, mtime, false));
    let uri = uri_for(&path);
    let cached = l.cache.large_path(&uri);
    std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
    thumbwrite::write_marker(&cached, &uri, mtime, None).unwrap();

    assert!(
        l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":true,"refresh":true}"#)
            == Control::Continue
    );
    assert_eq!(thumbed_file(&l.said()), "");
    assert_eq!(l.st.outstanding, 0);
    assert_eq!(l.pool.pending(), 0);

    let failed = l.cache.fail_path(&uri);
    std::fs::create_dir_all(failed.parent().unwrap()).unwrap();
    thumbwrite::write_marker(&failed, &uri, mtime, Some(l.tb.thumbs.fingerprint())).unwrap();
    assert!(
        l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#)
            == Control::Continue
    );
    assert_eq!(thumbed_file(&l.said()), "");
    assert_eq!(l.st.outstanding, 0);
    assert_eq!(l.pool.pending(), 0);
}

#[test]
fn corrupt_cached_png_with_intact_mtime_regenerates_on_refresh() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let (mut l, thumbs_rx) = png_loop("thumb-refresh-e2e", "/usr/bin/cp");
    let src = l.dir.join("photo.png");
    thumbwrite::write_marker(&src, "file:///source", 0, None).unwrap();
    let mtime = src.metadata().unwrap().mtime();
    l.st.listing = Listing::new();
    l.st.listing.push("photo.png", false);
    l.st.window_meta.insert(0, (0o100644, mtime, false));
    let table = l.tb.thumbs.fingerprint().to_owned();

    // First ask generates a valid stamped PNG in Cache.
    assert!(l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false}"#) == Control::Continue);
    assert_eq!(l.st.outstanding, 1);
    let first_done = thumbs_rx
        .recv_timeout(Duration::from_secs(15))
        .expect("initial thumbnail completes");
    assert!(matches!(first_done.result, Outcome::Ready(_)));
    report_done(&mut l.out, &mut l.st, &l.pool, first_done);
    let cached = PathBuf::from(thumbed_file(&l.said()));
    assert_eq!(cached, l.cache.large_path(&uri_for(&src)));
    let original = std::fs::read(&cached).unwrap();
    assert_eq!(png_text(&original, "Thumb::MTime"), Some(mtime.to_string()));
    let original_idat = valid_png_idat(&original).expect("initial cached PNG is decodable");

    // Corrupt pixel data after Thumb::MTime: Cache::lookup_for still sees Hit::Ready.
    let truncated = truncate_after_mtime_into_idat(&original);
    std::fs::write(&cached, &truncated).unwrap();
    assert_eq!(
        png_text(&truncated, "Thumb::MTime"),
        Some(mtime.to_string())
    );
    assert!(valid_png_idat(&truncated).is_none());
    assert!(matches!(
        l.cache.lookup_for(&src, mtime, &table, None),
        Hit::Ready(ref p) if *p == cached
    ));

    // A normal request still serves the corrupt Hit::Ready without regenerating.
    assert!(l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false}"#) == Control::Continue);
    assert_eq!(thumbed_file(&l.said()), cached.to_string_lossy());
    assert_eq!(l.st.outstanding, 0);
    assert_eq!(std::fs::read(&cached).unwrap(), truncated);

    // cacheOnly:true with refresh:true refuses to spawn a decoder and leaves disk untouched.
    assert!(
        l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":true,"refresh":true}"#)
            == Control::Continue
    );
    assert_eq!(thumbed_file(&l.said()), "");
    assert_eq!(l.st.outstanding, 0);
    assert_eq!(std::fs::read(&cached).unwrap(), truncated);

    // refresh:true with cacheOnly:false bypasses Hit::Ready and regenerates a valid PNG.
    assert!(
        l.request(r#"{"c":"thumb","rows":[0],"cacheOnly":false,"refresh":true}"#)
            == Control::Continue
    );
    assert!(l.said().is_empty());
    assert_eq!(l.st.outstanding, 1);
    let refreshed_done = thumbs_rx
        .recv_timeout(Duration::from_secs(15))
        .expect("refreshed thumbnail completes");
    assert!(matches!(refreshed_done.result, Outcome::Ready(_)));
    report_done(&mut l.out, &mut l.st, &l.pool, refreshed_done);
    let reply = thumbed_file(&l.said());
    assert_eq!(PathBuf::from(&reply), cached);

    let regenerated = std::fs::read(&cached).unwrap();
    assert_ne!(regenerated, truncated);
    assert_eq!(
        png_text(&regenerated, "Thumb::MTime"),
        Some(mtime.to_string())
    );
    let regenerated_idat = valid_png_idat(&regenerated).expect("regenerated PNG is valid");
    assert_eq!(regenerated_idat, original_idat);
}
