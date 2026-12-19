//! Regression tests for picker file-type filtering inside live recursive search sessions.
use super::PickerFilter;
use crate::backend::mime::Db;
use crate::backend::searchsession::Session;
use crate::backend::testdir::TestDir;
use std::sync::Arc;

#[test]
fn filtered_search_preserves_directory_symlinks_without_matching_glob() {
    let dir = TestDir::new("picker-search-symlink");
    let target = dir.dir("target-dir");
    let link = dir.join("linked-docs");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    dir.file("linked-notes.txt", "text");
    dir.file("linked-photo.png", "png");
    let root = dir.path().to_string_lossy().into_owned();
    let db = Arc::new(Db::from_str("50:image/png:*.png\n50:text/plain:*.txt\n"));

    for filter_line in [r#"{"pickerGlobs":["*.png"]}"#, r#"{"pickerMimes":["image/*"]}"#] {
        let mut session = Session::open_sync(&root, &root, false);
        session.picker_filter = PickerFilter::from_line(filter_line, Arc::clone(&db));
        let answer = session.answer("linked", 20);
        let names: Vec<_> = answer.rows.iter().map(|row| row.0.as_str()).collect();
        assert!(
            names.contains(&"linked-docs"),
            "{filter_line}: directory symlink must survive search filter, got {names:?}"
        );
        assert!(
            names.contains(&"linked-photo.png"),
            "{filter_line}: matching file must survive, got {names:?}"
        );
        assert!(
            !names.contains(&"linked-notes.txt"),
            "{filter_line}: excluded file must be dropped, got {names:?}"
        );
    }
}

#[test]
fn excluded_strong_match_does_not_suppress_allowed_typo_match_settled_or_streaming() {
    let dir = TestDir::new("picker-search-typo");
    // "report.txt" is an exact strong match for "report" but excluded by *.png.
    // "repot.png" is an allowed typo match (1-char deletion) that must still surface.
    dir.file("report.txt", "excluded strong match");
    dir.file("repot.png", "allowed typo match");
    let root = dir.path().to_string_lossy().into_owned();
    let db = Arc::new(Db::from_str("50:image/png:*.png\n50:text/plain:*.txt\n"));

    // Settled path:
    let mut session = Session::open_sync(&root, &root, false);
    session.picker_filter = PickerFilter::from_line(r#"{"pickerGlobs":["*.png"]}"#, Arc::clone(&db));
    let settled = session.answer("report", 20);
    let names: Vec<_> = settled.rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(
        names,
        ["repot.png"],
        "settled search must keep allowed typo match when strong match is excluded"
    );

    // Streaming path (walk_done = false forces score_walk):
    let mut session = Session::open_sync(&root, &root, false);
    session.picker_filter = PickerFilter::from_line(r#"{"pickerGlobs":["*.png"]}"#, Arc::clone(&db));
    session
        .walk_done
        .store(false, std::sync::atomic::Ordering::Release);
    let streaming = session.answer("report", 20);
    let names: Vec<_> = streaming.rows.iter().map(|row| row.0.as_str()).collect();
    assert_eq!(
        names,
        ["repot.png"],
        "streaming search must keep allowed typo match when strong match is excluded"
    );
}
