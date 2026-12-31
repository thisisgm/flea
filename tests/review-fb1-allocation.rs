use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static REFUSE: Cell<bool> = const { Cell::new(false) };
}

fn refusing() -> bool {
    REFUSE.try_with(Cell::get).unwrap_or(false)
}

fn with_refusal<T>(work: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            let _ = REFUSE.try_with(|flag| flag.set(false));
        }
    }
    REFUSE.with(|flag| flag.set(true));
    let _reset = Reset;
    work()
}

struct Allocator;
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            std::ptr::null_mut()
        } else {
            // SAFETY: Forwards the GlobalAlloc contract directly to std::alloc::System.
            unsafe { System.alloc(layout) }
        }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            std::ptr::null_mut()
        } else {
            // SAFETY: Forwards the GlobalAlloc contract directly to std::alloc::System.
            unsafe { System.alloc_zeroed(layout) }
        }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: Forwards the GlobalAlloc contract directly to std::alloc::System.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if refusing() {
            std::ptr::null_mut()
        } else {
            // SAFETY: Forwards the GlobalAlloc contract directly to std::alloc::System.
            unsafe { System.realloc(ptr, layout, size) }
        }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

#[path = "../src/backend/searchbits.rs"]
mod searchbits;
#[path = "../src/backend/searchblocks.rs"]
mod searchblocks;
#[path = "../src/backend/searchnames.rs"]
mod searchnames;

#[test]
fn review_fb1_storage_round_trip() {
    let mut names = searchnames::Names::new();
    let plain = names.intern(b"plain").unwrap();
    let raw = names.intern(b"dir\xff").unwrap();
    assert_eq!(names.intern(b"plain").unwrap(), plain);
    assert_eq!(names.len(), 2);
    let before = names.bytes(true);
    names.finish();
    assert_eq!(names.lookup_capacity(), 0);
    assert!(names.bytes(true) <= before);
    assert!(names.bytes(true) >= names.bytes(false));
    assert_eq!(names.get(raw), b"dir\xff");
    let plain_bits = names.bits(plain as usize);
    assert_eq!(plain_bits, searchbits::mask(b"plain"));
    let plain_hits = names.filter(plain_bits, 0);
    assert_eq!(
        plain_hits.names(0, names.len()).collect::<Vec<_>>(),
        [plain as usize, raw as usize]
    );
    let slash_hits = names.filter(searchbits::mask(b"plain/"), 0);
    assert_eq!(
        slash_hits.names(0, names.len()).collect::<Vec<_>>(),
        [raw as usize]
    );
    assert!(searchbits::possible(
        searchbits::mask(b"plain"),
        plain_bits,
        0
    ));
    assert!(!searchbits::possible(
        searchbits::mask(b"plain/"),
        plain_bits,
        0
    ));

    let mut blocks = searchblocks::Blocks::new();
    let parent = blocks.directory(&names, searchnames::EMPTY, plain).unwrap();
    let child = blocks.directory(&names, parent, raw).unwrap();
    assert_eq!(blocks.directory(&names, parent, raw).unwrap(), child);
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks.record(child), (raw, parent));
    assert_eq!(blocks.identity(child), Some((parent, raw)));
    assert_eq!(blocks.identity(searchnames::EMPTY), None);
    assert_eq!(
        blocks.text_len(child) as usize,
        String::from_utf8_lossy(b"plain/dir\xff").len()
    );
    let mut ancestors = vec![searchnames::EMPTY];
    blocks.ancestors(child, &mut ancestors);
    assert_eq!(ancestors, [raw, plain]);
    let mut kids = Vec::new();
    blocks.try_extend_children(parent, &mut kids).unwrap();
    assert_eq!(kids, [child]);
    let heads = blocks.bytes(false);
    blocks.add_row(parent, 0).unwrap();
    blocks.add_row(child, 2).unwrap();
    assert_eq!(
        (blocks.first_row(parent), blocks.first_row(child)),
        (Some(0), Some(2))
    );
    assert_eq!(blocks.dir_rows(parent).collect::<Vec<_>>(), [0]);
    assert_eq!(blocks.dir_spans_desc(child).unwrap(), [(2, 3)]);
    assert!(blocks.bits(child) != 0);
    const { assert!(searchblocks::MAX_DIR_ID < searchnames::EMPTY) };
    assert_eq!(blocks.bytes(false), heads);
    assert!(blocks.bytes(true) >= blocks.bytes(false));
    blocks.add_row(parent, 1).unwrap();
    blocks.add_row(child, 3).unwrap();
    blocks.swap_remove_row(parent, 1, child, 3).unwrap();
    assert_eq!(blocks.dir_rows(parent).collect::<Vec<_>>(), [0]);
    assert_eq!(blocks.dir_rows(child).collect::<Vec<_>>(), [1, 2]);
    blocks.remove_row(child, 2).unwrap();
    blocks.remove_row(child, 1).unwrap();
    assert_eq!(blocks.first_row(child), None);
    let before_finish = blocks.bytes(true);
    blocks.finish();
    assert_eq!(blocks.lookup_capacity(), 0);
    assert!(blocks.bytes(true) <= before_finish);
    assert_eq!(blocks.directory(&names, parent, raw).unwrap(), child);
    assert!(blocks.lookup_capacity() > 0);
}

#[test]
fn review_fb1_directory_allocation_child() {
    let Ok(case) = std::env::var("REVIEW_FB1_ALLOC_CASE") else {
        return;
    };
    let mut names = searchnames::Names::new();
    let bytes: &[u8] = if case == "raw" { b"dir\xff" } else { b"plain" };
    let id = names.intern(bytes).unwrap();
    let mut blocks = searchblocks::Blocks::new();
    let result = with_refusal(|| blocks.directory(&names, searchnames::EMPTY, id));
    assert_eq!(result, Err("allocation"));
}

#[test]
fn review_fb1_non_utf8_parent_reports_allocation_refusal() {
    for case in ["ascii", "raw"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--test-threads=1",
                "review_fb1_directory_allocation_child",
                "--nocapture",
            ])
            .env("REVIEW_FB1_ALLOC_CASE", case)
            .output()
            .unwrap();
        eprintln!(
            "case={case} status={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.status.success(),
            "{case} parent must return allocation refusal instead of aborting"
        );
    }
}

#[test]
fn review_fb1_span_allocation_child() {
    let Ok(case) = std::env::var("REVIEW_FB1_SPAN_CASE") else {
        return;
    };
    let mut names = searchnames::Names::new();
    let d0_name = names.intern(b"d0").unwrap();
    let d1_name = names.intern(b"d1").unwrap();
    let mut blocks = searchblocks::Blocks::new();
    let d0 = blocks
        .directory(&names, searchnames::EMPTY, d0_name)
        .unwrap();
    let d1 = blocks
        .directory(&names, searchnames::EMPTY, d1_name)
        .unwrap();
    match case.as_str() {
        "add_new_key" => {
            blocks.add_row(d0, 0).unwrap();
            let result = with_refusal(|| blocks.add_row(d0, 5));
            assert_eq!(result, Err("allocation"));
            assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), [0]);
        }
        "add_grow_vec" => {
            blocks.add_row(d0, 0).unwrap();
            blocks.add_row(d0, 10).unwrap();
            let mut refused = false;
            let mut expected = vec![0u32, 10];
            for step in 1..64u32 {
                let row = 10 + step * 2;
                let result = with_refusal(|| blocks.add_row(d0, row));
                if result == Err("allocation") {
                    refused = true;
                    assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), expected);
                    break;
                }
                assert_eq!(result, Ok(()));
                expected.push(row);
            }
            assert!(refused, "extra Vec growth must refuse allocation cleanly");
        }
        "remove_split_primary" => {
            for row in 0..3u32 {
                blocks.add_row(d0, row).unwrap();
            }
            let result = with_refusal(|| blocks.remove_row(d0, 1));
            assert_eq!(result, Err("allocation"));
            assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), [0, 1, 2]);
        }
        "remove_split_extra" => {
            blocks.add_row(d0, 0).unwrap();
            blocks.add_row(d0, 5).unwrap();
            let mut refused = false;
            let mut expected = vec![0u32, 5];
            for step in 0..64u32 {
                let base = 10 + step * 4;
                for r in base..base + 3 {
                    blocks.add_row(d0, r).unwrap();
                    expected.push(r);
                }
                let result = with_refusal(|| blocks.remove_row(d0, base + 1));
                if result == Err("allocation") {
                    refused = true;
                    assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), expected);
                    break;
                }
                assert_eq!(result, Ok(()));
                expected.retain(|&r| r != base + 1);
            }
            assert!(refused, "extra span split must refuse allocation cleanly");
        }
        "swap_remove_atomic" => {
            for row in 0..3u32 {
                blocks.add_row(d0, row).unwrap();
            }
            for row in 10..12u32 {
                blocks.add_row(d1, row).unwrap();
            }
            // Removing row 2 from d0 needs no split, but moving row 11 of d1 into slot 2 needs extra.
            let result = with_refusal(|| blocks.swap_remove_row(d0, 2, d1, 11));
            assert_eq!(result, Err("allocation"));
            assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), [0, 1, 2]);
            assert_eq!(blocks.dir_rows(d1).collect::<Vec<_>>(), [10, 11]);
        }
        "drop_subtree_children" => {
            blocks.add_row(d0, 0).unwrap();
            let mut expected_children = Vec::new();
            for idx in 0..16u32 {
                let child_name = names.intern(format!("c{idx}").as_bytes()).unwrap();
                let child = blocks.directory(&names, d0, child_name).unwrap();
                blocks.add_row(child, idx + 1).unwrap();
                expected_children.push(child);
            }
            let mut dirs = Vec::new();
            dirs.try_reserve(1).unwrap();
            dirs.push(d0);
            let result = with_refusal(|| blocks.try_extend_children(d0, &mut dirs));
            assert_eq!(result, Err("allocation"));
            assert_eq!(dirs, [d0]);
            assert_eq!(blocks.dir_rows(d0).collect::<Vec<_>>(), [0]);
            for (idx, &child) in expected_children.iter().enumerate() {
                assert_eq!(blocks.dir_rows(child).collect::<Vec<_>>(), [idx as u32 + 1]);
            }
            blocks.try_extend_children(d0, &mut dirs).unwrap();
            assert_eq!(dirs.len(), 1 + expected_children.len());
        }
        other => panic!("unknown span allocation case: {other}"),
    }
}

#[test]
fn review_fb1_span_growth_reports_allocation_refusal() {
    for case in [
        "add_new_key",
        "add_grow_vec",
        "remove_split_primary",
        "remove_split_extra",
        "swap_remove_atomic",
        "drop_subtree_children",
    ] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "--test-threads=1",
                "review_fb1_span_allocation_child",
                "--nocapture",
            ])
            .env("REVIEW_FB1_SPAN_CASE", case)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        eprintln!(
            "case={case} status={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{case} must run and return allocation refusal instead of aborting; stdout={stdout}"
        );
    }
}
