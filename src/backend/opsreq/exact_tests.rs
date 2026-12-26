// A transfer item names a file that is not UTF-8 by its lossy spelling, kept apart so tests.rs stays inside its ceiling.
use super::super::transferitem_line;

#[test]
fn an_item_line_shows_a_raw_name_in_its_display_spelling() {
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    let exact = std::ffi::OsStr::from_bytes(b"clip-\xff.txt")
        .exact_text()
        .into_owned();
    for ok in [true, false] {
        let line = transferitem_line(12, 0, &exact, ok, "denied");
        assert_eq!(
            crate::json::field_str(&line, "name").as_deref(),
            Some("clip-\u{fffd}.txt"),
            "{line}"
        );
    }
}

#[test]
fn l8_a_raw_name_keeps_the_whole_transfers_total() {
    use super::super::spawn_total;
    use flea::bytename::ExactText as _;
    use std::os::unix::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    let dir = crate::backend::testdir::TestDir::new("totalraw");
    let paths: Vec<String> = [&b"clip-\xff.txt"[..], b"plain.txt"]
        .iter()
        .map(|name| {
            let path = dir.path().join(std::ffi::OsStr::from_bytes(name));
            std::fs::write(&path, "12345").unwrap();
            path.exact_text().into_owned()
        })
        .collect();
    let settled = Arc::new(AtomicU64::new(0));
    let sweeping = Arc::new(AtomicBool::new(true));
    let dest = dir.dir("to");
    spawn_total(Default::default(), &paths, &dest, None, &Arc::new(AtomicBool::new(false)), &settled, &sweeping);
    let started = std::time::Instant::now();
    while settled.load(Ordering::Relaxed) == 0 && started.elapsed().as_secs() < 5 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    sweeping.store(false, Ordering::Relaxed);
    assert_eq!(settled.load(Ordering::Relaxed), 10);
}
