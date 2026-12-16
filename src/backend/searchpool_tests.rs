use super::*;
use std::sync::Barrier;
use std::thread::{self, ThreadId};

const TEST_WORKERS: usize = 4;

fn crew(pool: &Pool) -> Vec<ThreadId> {
    let barrier = Barrier::new(TEST_WORKERS);
    pool.run((0..TEST_WORKERS).map(|_| {
        || {
            barrier.wait();
            thread::current().id()
        }
    }))
}

#[test]
fn reuses_helpers_and_runs_partition_zero_on_the_caller() {
    let pool = Pool::new(TEST_WORKERS, IDLE_TIMEOUT);
    let first = crew(&pool);
    let second = crew(&pool);
    assert_eq!(first[0], thread::current().id());
    assert_eq!(second[0], first[0]);
    let helpers: std::collections::HashSet<_> = first[1..].iter().copied().collect();
    assert_eq!(helpers.len(), TEST_WORKERS - 1);
    assert_eq!(helpers, second[1..].iter().copied().collect());
}

#[test]
fn idle_helpers_exit_and_the_next_dispatch_replaces_them() {
    let pool = Pool::new(TEST_WORKERS, Duration::from_millis(20));
    let first = crew(&pool);
    let state = pool.shared.state.lock().expect("pool state");
    let (state, _) = pool
        .shared
        .done
        .wait_timeout_while(state, Duration::from_secs(5), |state| state.live > 0)
        .expect("pool state");
    assert_eq!(state.live, 0);
    drop(state);

    let second = crew(&pool);
    assert_eq!(first[0], second[0]);
    assert!(first[1..].iter().all(|id| !second[1..].contains(id)));
}

#[test]
fn nested_calls_run_inline_while_the_pool_is_busy() {
    let (done, reply) = std::sync::mpsc::channel();
    let tester = thread::spawn(move || {
        let pool = Pool::new(2, IDLE_TIMEOUT);
        let callers = pool.run((0..2).map(|_| {
            || {
                let caller = thread::current().id();
                let results = pool.run((0..3).map(|n| move || (n, thread::current().id())));
                assert_eq!(results, [(0, caller), (1, caller), (2, caller)]);
                caller
            }
        }));
        assert_ne!(callers[0], callers[1]);
        done.send(()).expect("test is waiting");
    });
    reply
        .recv_timeout(Duration::from_secs(5))
        .expect("nested calls must finish without waiting for dispatch");
    tester.join().expect("nested calls test passed");
}

#[test]
fn one_worker_or_one_task_runs_inline() {
    let caller = thread::current().id();
    for (workers, count) in [(1, 3), (TEST_WORKERS, 1), (TEST_WORKERS, 0)] {
        let pool = Pool::new(workers, IDLE_TIMEOUT);
        let results = pool.run((0..count).map(|n| move || (n * n, thread::current().id())));
        let expected: Vec<_> = (0..count).map(|n| (n * n, caller)).collect();
        assert_eq!(results, expected);
        assert_eq!(pool.shared.lock().live, 0);
    }
}

#[test]
fn propagates_panics_after_draining_borrowed_tasks() {
    let (done, reply) = std::sync::mpsc::channel();
    let tester = thread::spawn(move || {
        let pool = Pool::new(TEST_WORKERS, IDLE_TIMEOUT);
        for panic_at in [0, 1] {
            let mut slots = [0; TEST_WORKERS];
            let panic = catch_unwind(AssertUnwindSafe(|| {
                pool.run(slots.iter_mut().enumerate().map(|(at, slot)| {
                    move || {
                        if at == panic_at {
                            std::panic::panic_any(panic_at);
                        }
                        *slot = at + 1;
                    }
                }));
            }))
            .expect_err("pool must propagate the original panic");
            assert_eq!(panic.downcast_ref::<usize>(), Some(&panic_at));
            for (at, slot) in slots.into_iter().enumerate() {
                assert_eq!(slot, if at == panic_at { 0 } else { at + 1 });
            }
            assert_eq!(pool.run((0..TEST_WORKERS).map(|n| move || n)), [0, 1, 2, 3]);
        }
        done.send(()).expect("test is waiting");
    });
    reply
        .recv_timeout(Duration::from_secs(5))
        .expect("panic recovery finished");
    tester.join().expect("panic recovery test passed");
}

// Full session rankings, including rows beyond the tie-cut window.
mod golden {
    use super::{POOL, TEST_WORKERS};
    use crate::backend::searchindex::Index;
    use crate::backend::searchsession::Session;
    use crate::backend::testdir::TestDir;

    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0100_0000_01b3;

    const QUERIES: [&str; 6] = [
        "re",
        "render_frame.rs",
        "redner_frame.rs",
        "editor render",
        "rndrfrm",
        "editor/render",
    ];

    #[test]
    fn matches_base_ranked_bytes() {
        let dir = TestDir::new("querypoolgolden");
        let root = dir.path().to_str().expect("UTF-8 fixture root");
        let mut session = Session::open_sync(root, root, false);
        session.priors = None;
        session.score_scratch.pinned_cores = Some(TEST_WORKERS);

        let mut index = Index::new();
        for id in (0..38_000).rev() {
            let dir = if id % 2 == 0 { "editor" } else { "archive" };
            assert!(index.push(format!("{dir}/render_{id}.rs"), false));
        }
        for path in [
            "editor/src/render_frame.rs",
            "editor/main-render-frame.rs",
            "render_frame.rs",
            "render_frame.rs.bak",
            "projects/editor/render.rs",
        ] {
            assert!(index.push(path, false));
        }
        index.finish();
        *session.index.lock().expect("fixture index") = index;

        let mut snapshots = Vec::new();
        for (at, query) in QUERIES.into_iter().enumerate() {
            let completed = POOL.with(|pool| pool.shared.lock().completed);
            let answer = session.query(at + 1, query, 16).expect("fresh query");
            assert!(
                POOL.with(|pool| pool.shared.lock().completed) > completed,
                "query {query:?} must execute helper work"
            );
            let mut rows = answer.rows;
            while let Some(rest) = session.take_rest_chunk(usize::MAX, rows.len()) {
                rows.extend(rest);
            }
            assert_eq!(rows.len(), answer.total);
            let bytes = rows.into_iter().flat_map(|(path, dir, link)| {
                path.into_bytes()
                    .into_iter()
                    .chain([0, u8::from(dir), u8::from(link)])
            });
            let digest = bytes.fold(FNV_OFFSET, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
            });
            snapshots.push((answer.total, digest));
        }
        // Captured from 12cf57071 with the same fixture and four partitions.
        assert_eq!(
            snapshots,
            [
                (38_005, 4_488_562_772_134_809_824),
                (3, 6_714_262_890_604_768_277),
                (3, 13_183_832_632_472_073_259),
                (19_003, 5_203_645_425_032_625_212),
                (4, 10_854_486_277_412_045_178),
                (19_003, 14_720_912_983_132_300_648),
            ]
        );
    }
}
