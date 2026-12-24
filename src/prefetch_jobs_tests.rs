use super::*;
use crate::backend::testdir::TestDir;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Barrier;

#[test]
fn every_job_runs_once_and_a_running_job_can_add_more() {
    let queue = Queue::default();
    let ran = Arc::new(AtomicUsize::new(0));
    for _ in 0..50 {
        let ran = Arc::clone(&ran);
        queue.later(move |queue| {
            let nested = Arc::clone(&ran);
            ran.fetch_add(1, Ordering::Relaxed);
            queue.first(move |_| {
                nested.fetch_add(1, Ordering::Relaxed);
            });
        });
    }
    queue.run();
    assert_eq!(ran.load(Ordering::Relaxed), 100);
}

#[test]
fn eight_jobs_wait_for_the_disk_at_the_same_time() {
    let queue = Queue::default();
    // Each job waits for all the others, so fewer threads would never finish.
    let together = Arc::new(Barrier::new(THREADS));
    for _ in 0..THREADS {
        let together = Arc::clone(&together);
        queue.first(move |_| {
            together.wait();
        });
    }
    queue.run();
}

#[test]
fn several_links_to_one_file_are_read_once_and_anything_else_is_refused() {
    let dir = TestDir::new("jobs-claim");
    let file = dir.file("real.cache-12", "x");
    let queue = Queue::default();
    for name in ["old.cache-9", "old.cache-10"] {
        std::os::unix::fs::symlink(&file, dir.join(name)).unwrap();
    }
    assert!(claim_file(&queue, &dir.join("old.cache-9")).is_some());
    assert!(claim_file(&queue, &dir.join("old.cache-10")).is_none());
    assert!(claim_file(&queue, &file).is_none());
    let fifo = dir.join("fifo");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status();
    assert!(made.unwrap().success());
    assert!(claim_file(&queue, &fifo).is_none());
    assert!(claim_file(&queue, dir.path()).is_none());
}

#[test]
fn files_and_bytes_stop_at_their_limits() {
    let queue = Queue::default();
    for number in 0..MAX_FILES {
        assert!(queue.claim(Path::new(&format!("/{number}"))));
    }
    assert!(!queue.claim(Path::new("/one more")));
    assert_eq!(queue.grant(MAX_TOTAL_BYTES - 10), MAX_TOTAL_BYTES - 10);
    assert_eq!(queue.grant(100), 10);
    assert_eq!(queue.grant(100), 0);
}

#[test]
fn a_file_counts_only_the_bytes_asked_for() {
    let dir = TestDir::new("jobs-cap");
    let queue = Queue::default();
    let asked = |name: &str, ask: &dyn Fn(&Path)| {
        let before = queue.lock().bytes;
        ask(&dir.file(name, &"x".repeat(1000)));
        queue.lock().bytes - before
    };
    assert_eq!(asked("capped", &|path| advise_file(&queue, path, 300)), 300);
    assert_eq!(
        asked("whole", &|path| advise_file(&queue, path, 5000)),
        1000
    );
    let ends = asked("ends", &|path| advise_ends(&queue, path, 300, 100));
    assert_eq!(ends, 400);
    // The two ends never overlap in a short file.
    let short = asked("short", &|path| advise_ends(&queue, path, 800, 800));
    assert_eq!(short, 1000);
}
