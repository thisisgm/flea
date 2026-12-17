use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::thumbcache::{Cache, Hit};
use crate::backend::thumbs::{run_one_in, Outcome};
use crate::backend::thumbspec::Thumbnailers;
use std::{path::Path, sync::Arc, time::Duration};

const MTIME: i64 = 1787790423;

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
    std::fs::write(&path, crate::tiff_preview_fixtures::oversized()[1].as_slice()).unwrap();
    let (outcome, seen, cache, specs) = run_stub(&d, &path, 1);
    assert!(!seen, "the stub helper was spawned for an over-budget BigTIFF");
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
    let path = d.join("small.tif");
    std::fs::write(&path, crate::tiff_preview_fixtures::small(true, 1)).unwrap();
    let (_, seen, _, _) = run_stub(&d, &path, 2);
    assert!(seen, "the stub helper never ran for a small BigTIFF");
}

#[test]
fn only_image_types_are_read_for_the_budget() {
    let d = TestDir::new("tiffbudget-mime");
    let path = d.join("huge.gif");
    std::fs::write(&path, crate::tiff_preview_fixtures::oversized()[1].as_slice()).unwrap();
    let tables = tables_at(&d, &[]);
    let (cache, table) = (&tables.cache, tables.specs.fingerprint());
    let hit = || cache.lookup(&path, MTIME, table);
    for mime in ["video/mp4", "application/pdf", "audio/mpeg", "text/plain"] {
        assert!(!image_mime(&tables.aliases, mime), "{}", mime);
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
        assert!(image_mime(&tables.aliases, mime), "{}", mime);
    }
    assert!(!admit(&tables, &job_for(&path, "image/gif")));
    assert!(matches!(hit(), Hit::Failed));
}
