use super::*;
use crate::backend::copyfile::{copy_any, test_take_buffers, Progress};
use crate::backend::{fsinfo, testdir::TestDir};
use std::cell::Cell;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
enum Route {
    Real,
    Clone,
    Range,
    FallbackAfter(usize),
}

#[derive(Clone, Copy)]
enum CacheStat {
    Real,
    Counts(u64, u64),
    Err(i32),
}

thread_local! {
    static ROUTE: Cell<Route> = const { Cell::new(Route::Real) };
    static SLICES: Cell<usize> = const { Cell::new(0) };
    static CLONES: Cell<usize> = const { Cell::new(0) };
    static CACHESTAT: Cell<CacheStat> = const { Cell::new(CacheStat::Real) };
    static CACHESTAT_CALLS: Cell<usize> = const { Cell::new(0) };
}

struct Override;

impl Override {
    fn set(route: Route) -> Self {
        Self::with_cachestat(route, CacheStat::Counts(0, 0))
    }

    fn with_cachestat(route: Route, state: CacheStat) -> Self {
        ROUTE.set(route);
        SLICES.set(0);
        CLONES.set(0);
        CACHESTAT.set(state);
        CACHESTAT_CALLS.set(0);
        Self
    }
}

impl Drop for Override {
    fn drop(&mut self) {
        ROUTE.set(Route::Real);
        CACHESTAT.set(CacheStat::Real);
    }
}

pub(super) fn cachestat_override(_source: &File, _length: u64) -> Option<io::Result<CacheCounts>> {
    match CACHESTAT.get() {
        CacheStat::Real => None,
        CacheStat::Counts(dirty, writeback) => {
            CACHESTAT_CALLS.set(CACHESTAT_CALLS.get() + 1);
            Some(Ok([dirty + writeback, dirty, writeback, 0, 0]))
        }
        CacheStat::Err(errno) => {
            CACHESTAT_CALLS.set(CACHESTAT_CALLS.get() + 1);
            Some(Err(io::Error::from_raw_os_error(errno)))
        }
    }
}

pub(super) fn clone_override(mut source: &File, mut dest: &File) -> Option<io::Result<bool>> {
    match ROUTE.get() {
        Route::Real => None,
        Route::Clone => {
            CLONES.set(CLONES.get() + 1);
            Some(io::copy(&mut source, &mut dest).map(|_| true))
        }
        _ => {
            CLONES.set(CLONES.get() + 1);
            Some(Ok(false))
        }
    }
}

pub(super) fn range_override(
    source: &File,
    mut dest: &File,
    len: usize,
) -> Option<io::Result<usize>> {
    let count = SLICES.get();
    match ROUTE.get() {
        Route::Real => return None,
        Route::Clone => panic!("a successful clone must skip range copy"),
        Route::FallbackAfter(limit) if count >= limit => {
            return Some(Err(io::Error::from_raw_os_error(libc::EXDEV)));
        }
        _ => {}
    }
    SLICES.set(count + 1);
    Some(io::copy(&mut source.take(len as u64), &mut dest).map(|n| n as usize))
}

fn run(
    src: &Path,
    dst: &Path,
    cancel: &AtomicBool,
    sink: &mut dyn FnMut(u64, u64),
) -> Result<(), crate::error::FleaError> {
    copy_any(
        src,
        dst,
        &mut Progress {
            cancel,
            on_bytes: sink,
            tree: None,
            partial: None,
            manifest: None,
            durability: None,
            for_move: false,
            copied_entries: 0,
        },
    )
}

#[test]
fn range_copy_reports_bounded_slices_and_streams_from_the_current_offset_on_refusal() {
    let dir = TestDir::new("copy-range-fallback");
    let src = dir.file("source", "");
    let dst = src.with_file_name("copy");
    let mut bytes = vec![13; SLICE_BYTES * 2];
    bytes[SLICE_BYTES..].fill(29);
    bytes.push(41);
    std::fs::write(&src, &bytes).unwrap();
    let _route = Override::set(Route::FallbackAfter(1));
    let mut reports = Vec::new();
    run(&src, &dst, &AtomicBool::new(false), &mut |done, total| {
        assert_eq!(total, bytes.len() as u64);
        reports.push(done);
    })
    .unwrap();
    assert_eq!(CLONES.get(), 1);
    assert_eq!(SLICES.get(), 1);
    assert_eq!(reports.first().copied(), Some(SLICE_BYTES as u64));
    assert_eq!(reports.last().copied(), Some(bytes.len() as u64));
    assert_eq!(std::fs::read(&dst).unwrap(), bytes);
}

#[test]
fn range_copy_cancel_discards_the_stage_before_a_second_slice() {
    let _route = Override::set(Route::Range);
    let dir = TestDir::new("copy-range-cancel");
    let src = dir.file("source", "");
    let dst = src.with_file_name("copy");
    std::fs::write(&src, vec![3; SLICE_BYTES + 1]).unwrap();
    let cancel = AtomicBool::new(false);
    let err = run(&src, &dst, &cancel, &mut |done, _| {
        assert_eq!(done, SLICE_BYTES as u64);
        cancel.store(true, Ordering::Relaxed);
    })
    .unwrap_err();
    assert_eq!(err.msg, "cancelled");
    assert_eq!(SLICES.get(), 1);
    assert!(!dst.exists());
    assert!(crate::backend::copystage_tests::parts(dst.parent().unwrap()).is_empty());
}

#[test]
fn clone_and_range_copy_both_discard_a_source_changed_after_progress() {
    let dir = TestDir::new("copy-kernel-torn");
    let src = dir.file("source", "");
    let dst = src.with_file_name("copy");
    let bytes = vec![6; SLICE_BYTES + 1];
    for route in [Route::Clone, Route::Range] {
        let _route = Override::set(route);
        std::fs::write(&src, &bytes).unwrap();
        let mut edited = false;
        let err = run(&src, &dst, &AtomicBool::new(false), &mut |done, total| {
            if !edited {
                match route {
                    Route::Clone => assert_eq!(done, total),
                    Route::Range => assert_eq!(done, SLICE_BYTES as u64),
                    _ => unreachable!(),
                }
                std::fs::OpenOptions::new()
                    .write(true)
                    .open(&src)
                    .unwrap()
                    .set_len(done)
                    .unwrap();
                if done == total {
                    std::fs::write(&src, b"replaced").unwrap();
                }
                edited = true;
            }
        })
        .unwrap_err();
        assert!(err.msg.contains("changed during the copy"));
        assert_eq!(CLONES.get(), 1);
        // The second range probe sees EOF after the first progress callback truncates the file.
        assert_eq!(SLICES.get(), 2 * usize::from(matches!(route, Route::Range)));
        assert!(!dst.exists());
        assert!(crate::backend::copystage_tests::parts(dst.parent().unwrap()).is_empty());
    }
}

#[test]
fn tree_stream_fallback_reuses_one_buffer_and_one_space_sample() {
    let _route = Override::set(Route::FallbackAfter(0));
    let dir = TestDir::new("copy-tree-buffer");
    let src = dir.dir("source");
    let dst = src.with_file_name("copy");
    let bytes = vec![b'x'; 32 * 1024];
    for leaf in ["a", "nested/b", "nested/c"] {
        let file = src.join(leaf);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, &bytes).unwrap();
    }
    test_take_buffers();
    fsinfo::test_reset_statfs();
    run(&src, &dst, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(CLONES.get(), 3);
    assert_eq!(test_take_buffers(), vec![bytes.len()]);
    assert_eq!(
        fsinfo::statfs_calls(),
        3,
        "root source, staging parent, and tree space"
    );
    assert_eq!(std::fs::read(dst.join("nested/c")).unwrap(), bytes);
}

#[test]
fn clone_and_range_classify_raw_errnos() {
    for errno in [
        libc::EAGAIN,
        libc::EXDEV,
        libc::EOPNOTSUPP,
        libc::EINVAL,
        libc::ENOTTY,
        libc::ENOSYS,
        libc::EINTR,
    ] {
        assert!(!clone_result(Err(io::Error::from_raw_os_error(errno))).unwrap());
        assert_eq!(
            range_result(Err(io::Error::from_raw_os_error(errno))).unwrap(),
            None
        );
    }
    for errno in [libc::EIO, libc::ENOMEM, libc::ENOSPC, libc::EDQUOT] {
        assert_eq!(
            clone_result(Err(io::Error::from_raw_os_error(errno)))
                .unwrap_err()
                .raw_os_error(),
            Some(errno)
        );
        assert_eq!(
            range_result(Err(io::Error::from_raw_os_error(errno)))
                .unwrap_err()
                .raw_os_error(),
            Some(errno)
        );
    }
}

#[test]
fn cachestat_streams_dirty_small_files_and_clones_clean_failed_or_larger_files() {
    let dir = TestDir::new("copy-cachestat-clone");
    let small = vec![b's'; DIRTY_STREAM_MAX as usize];
    let large = vec![b'l'; DIRTY_STREAM_MAX as usize + 1];
    let (small_src, large_src) = (dir.file("small", ""), dir.file("large", ""));
    std::fs::write(&small_src, &small).unwrap();
    std::fs::write(&large_src, &large).unwrap();
    for (tag, route, state) in [
        ("dirty-clone", Route::Clone, CacheStat::Counts(1, 0)),
        ("dirty-range", Route::Range, CacheStat::Counts(1, 0)),
        ("wb-clone", Route::Clone, CacheStat::Counts(0, 1)),
    ] {
        let dst = dir.path().join(tag);
        let _ov = Override::with_cachestat(route, state);
        run(&small_src, &dst, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((CLONES.get(), SLICES.get(), CACHESTAT_CALLS.get()), (0, 0, 1), "{tag}");
        assert_eq!(std::fs::read(&dst).unwrap(), small);
    }
    for (tag, state) in [
        ("clean", CacheStat::Counts(0, 0)),
        ("enosys", CacheStat::Err(libc::ENOSYS)),
        ("eperm", CacheStat::Err(libc::EPERM)),
    ] {
        let dst = dir.path().join(tag);
        let _ov = Override::with_cachestat(Route::Clone, state);
        run(&small_src, &dst, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!((CLONES.get(), CACHESTAT_CALLS.get()), (1, 1), "{tag}");
        assert_eq!(std::fs::read(&dst).unwrap(), small);
    }
    let dst = dir.path().join("dirty-large");
    let _ov = Override::with_cachestat(Route::Clone, CacheStat::Counts(16, 0));
    run(&large_src, &dst, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!((CLONES.get(), CACHESTAT_CALLS.get()), (1, 0));
    assert_eq!(std::fs::read(&dst).unwrap(), large);
}
