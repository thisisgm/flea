use super::super::{Matcher, Run};
use super::glob_prefix;
use crate::ui_logic_listing_filter::STEPS;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct CountingAllocator;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn scalar_exact(query: &str, name: &str) -> Option<Run> {
    let pattern: Vec<_> = query.to_ascii_lowercase().chars().collect();
    let name: Vec<_> = name.to_ascii_lowercase().chars().collect();
    // A leading star already considers every start from offset zero.
    let last_start = if query.starts_with('*') {
        0
    } else {
        name.len()
    };
    (0..=last_start)
        .find_map(|start| glob_prefix(&name[start..], &pattern).map(|len| Run { start, len }))
}

fn wide_cases(mut test: impl FnMut(&'static str, &str, &str, bool, &mut Matcher)) {
    for len in [512, 1024, 2048, 3968] {
        let path = format!("/{}", "x".repeat(127)).repeat(len / 128);
        let mut late = path.clone();
        late.replace_range(len - 1.., "B");
        let questions = "?".repeat(len / 2 - 1);
        for (case, query, expected) in [
            (
                "missing first anchor",
                format!("*z{questions}b"),
                [false; 3],
            ),
            (
                "missing last anchor",
                format!("*x{questions}b"),
                [false, true, false],
            ),
            ("overlapping starts", format!("*x{questions}x"), [true; 3]),
            (
                "alternating literals",
                format!("*{}b", "x?".repeat(len / 4)),
                [false, true, false],
            ),
            (
                "alternating starts",
                format!("*{}x", "x?".repeat(len / 4)),
                [true; 3],
            ),
            (
                "interior miss",
                format!("*x{}yxx", &questions[2..]),
                [false; 3],
            ),
            (
                "isolated starts",
                format!("*xy{}x", &questions[1..]),
                [false; 3],
            ),
            (
                "separate parts",
                format!("{}b", "*x?".repeat(len / 4)),
                [false, true, false],
            ),
        ] {
            let mut matcher = Matcher::new(&query).unwrap();
            assert!(matcher.ascii_glob.is_some());
            for (name, hits) in [&path, &late, &path].into_iter().zip(expected) {
                test(case, &query, name, hits, &mut matcher);
            }
        }
    }
}

#[test]
fn wide_glob_matches_scalar_within_the_linear_bound() {
    let mut failures = Vec::new();
    wide_cases(|case, query, name, hits, matcher| {
        let expected = scalar_exact(query, name);
        assert_eq!(expected.is_some(), hits, "{case}");
        if hits && query.ends_with('b') {
            assert_eq!(
                expected,
                Some(Run {
                    start: 0,
                    len: name.len()
                })
            );
        }
        for exact in [true, false] {
            STEPS.with(|steps| steps.set(0));
            if exact {
                assert_eq!(matcher.exact(name), expected, "{case}");
            } else {
                assert_eq!(matcher.holds(name), expected.is_some(), "{case}");
            }
            let cost = STEPS.with(Cell::get);
            let anchor_miss =
                case == "missing first anchor" || (case == "missing last anchor" && !hits);
            let linear_bound = (3 * name.len() + 8) as u64;
            let bound = if anchor_miss {
                name.len() as u64
            } else {
                linear_bound
            };
            if exact {
                eprintln!(
                    "{case}, {} bytes, match={}: {cost} / {bound} steps (linear: {linear_bound})",
                    name.len(),
                    expected.is_some()
                );
            }
            if cost == 0 || cost > bound {
                failures.push((case, name.len(), exact, cost, bound));
            }
        }
    });
    assert!(
        failures.is_empty(),
        "wide glob work exceeded bound: {failures:?}"
    );
}

#[test]
fn wide_glob_does_not_allocate_per_search() {
    let mut failures = Vec::new();
    wide_cases(|case, _, name, _, matcher| {
        let before = ALLOCATIONS.with(Cell::get);
        std::hint::black_box(matcher.exact(name));
        let after_exact = ALLOCATIONS.with(Cell::get);
        std::hint::black_box(matcher.holds(name));
        let after_holds = ALLOCATIONS.with(Cell::get);
        if before != after_holds {
            failures.push((
                case,
                name.len(),
                after_exact - before,
                after_holds - after_exact,
            ));
        }
    });
    assert!(
        failures.is_empty(),
        "wide glob search allocations (case, bytes, exact, holds): {failures:?}"
    );
}

#[test]
fn pasted_glob_falls_back_when_its_combined_mask_tables_exceed_the_cap() {
    for parts in [16, 17, 400] {
        let query = "*a?a".repeat(parts);
        let mut matcher = Matcher::new(&query).unwrap();
        assert_eq!(
            matcher.ascii_glob.is_some(),
            parts == 16,
            "{parts} masked parts"
        );
        let hit = format!("---{}.done", "AbA.".repeat(parts));
        let miss = format!("---{}.done", "AbA.".repeat(parts - 1));
        for name in [&hit, &miss] {
            let expected = scalar_exact(&query, name);
            assert_eq!(matcher.exact(name), expected);
            assert_eq!(matcher.holds(name), expected.is_some());
        }
    }
}

#[test]
fn wide_glob_keeps_the_earliest_span_after_failed_overlapping_starts() {
    for len in [257, 384, 385, 512, 513, 897] {
        let part = format!("X{}Yx", "?".repeat(len - 3));
        let matched = format!("X{}Yx", "x".repeat(len - 3));
        let query = format!("?{part}?**??{part}?*DONE");
        let mut matcher = Matcher::new(&query).unwrap();
        assert!(matcher.ascii_glob.is_some());
        for prefix in ["xxxxx", "--xxxxxxx", "xxxxxxxxxxxx"] {
            let name = format!("{prefix}{matched}...xx{matched}.done.done");
            let expected = scalar_exact(&query, &name);
            assert!(expected.is_some());
            assert_eq!(matcher.exact(&name), expected);
            assert!(matcher.holds(&name));
            let miss = name.replace(".done", ".miss");
            assert_eq!(matcher.exact(&miss), scalar_exact(&query, &miss));
            assert!(!matcher.holds(&miss));
        }
    }
}

#[test]
fn wide_glob_packs_changing_mismatches_within_its_word_ceiling() {
    for len in [512, 1024, 2048, 3968] {
        let part = format!("{}x", "x?".repeat(len / 4));
        let query = format!("*{part}");
        // Two bad bytes of opposite parity reject every start at a changing position.
        let mut miss = "x".repeat(len);
        miss.replace_range(len / 2 - 1..=len / 2, "yy");
        let hit = format!("{miss}{}", "x".repeat(part.len()));
        let mut matcher = Matcher::new(&query).unwrap();
        for name in [&miss, &hit, &miss] {
            let expected = scalar_exact(&query, name);
            assert_eq!(expected.is_some(), name == &hit);
            STEPS.with(|steps| steps.set(0));
            let before = ALLOCATIONS.with(Cell::get);
            let found = matcher.exact(name);
            assert_eq!(ALLOCATIONS.with(Cell::get), before);
            let cost = STEPS.with(Cell::get);
            assert_eq!(found, expected);
            assert_eq!(matcher.holds(name), expected.is_some());
            let words = part.len().div_ceil(128);
            let ceiling = ((words + 4) * name.len() + 8) as u64;
            eprintln!(
                "changing mismatches, {} bytes, match={}: {cost} / {ceiling} steps",
                name.len(),
                found.is_some()
            );
            assert!(cost > 0 && cost <= ceiling);
        }
    }
}
