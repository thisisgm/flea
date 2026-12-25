// Viewport size requests, worker scheduling and generation-checked result publication.
use crate::backend::dirsize::CachedSize;
use crate::backend::dirsizeworker::Done;
use crate::backend::proto::dircount::{CachedCount, DirCount, DirSizeMode};
use crate::backend::proto::{dircounted_line, dirsized_line};
use crate::backend::state::State;
use std::io::Write;

// A request from a replaced numbering must neither start nor cancel a current row.
pub fn current(st: &State, line: &str) -> bool {
    crate::json::field_usize(line, "listing").is_none_or(|listing| listing as u64 == st.generation)
}

pub fn cancel(st: &mut State, rows: &[usize], line: &str) {
    if !current(st, line) {
        return;
    }
    if rows.is_empty() {
        st.dirsize_queue.clear();
        st.dircounts.clear();
        st.dircount_queue.clear();
        st.dirsize_worker.cancel();
    } else {
        st.dirsize_queue.retain(|row| !rows.contains(row));
        st.dircount_queue.retain(|row| !rows.contains(row));
        st.dirsize_worker.cancel_rows(rows);
    }
}

// Every item-count check (including cached freshness validation) runs on the bounded worker
// so a stalled local FUSE mount can never block the backend request loop.
pub fn queue_dircounts(st: &mut State, rows: &[usize], mode: DirSizeMode) {
    if st.dircount_mode != mode {
        st.dircounts.clear();
        st.dircount_queue.clear();
        st.dirsize_worker.cancel_mode(st.dircount_mode);
        st.dircount_mode = mode;
    }
    for &row in rows {
        if row >= st.listing.len() || !st.listing.is_dir(row) {
            continue;
        }
        if st.dircount_queue.contains(&row) || st.dirsize_worker.contains(row, mode) {
            continue;
        }
        st.dircount_queue.push(row);
    }
}

pub fn queue_dirsizes(out: &mut impl Write, st: &mut State, rows: &[usize]) {
    if st.dircount_mode != DirSizeMode::Size
        || !st.dircounts.is_empty()
        || !st.dircount_queue.is_empty()
    {
        st.dircounts.clear();
        st.dircount_queue.clear();
        if st.dircount_mode.is_items() {
            st.dirsize_worker.cancel_mode(st.dircount_mode);
        }
        st.dircount_mode = DirSizeMode::Size;
    }
    for &row in rows {
        if row >= st.listing.len() || !st.listing.is_dir(row) {
            continue;
        }
        if let Some(&answer) = st.dirsizes.get(&row) {
            let size = answer.size();
            writeln!(
                out,
                "{}",
                super::rowguard::stamped(
                    dirsized_line(row, size.bytes, size.partial, 0.0),
                    st.generation
                )
            )
            .ok();
            continue;
        }
        // A folder walked under an earlier listing and unchanged since answers without a walk.
        if let Some(bytes) = st.settled.get(&st.listing.path(&st.base, row)) {
            st.dirsizes.insert(row, CachedSize::Watched(bytes));
            let size = crate::backend::dirsize::DirSize {
                bytes,
                partial: false,
            };
            crate::backend::answersizes::learn(st, row, size);
            writeln!(
                out,
                "{}",
                super::rowguard::stamped(dirsized_line(row, bytes, false, 0.0), st.generation)
            )
            .ok();
            continue;
        }
        if st.dirsize_queue.contains(&row) || st.dirsize_worker.contains(row, DirSizeMode::Size) {
            continue;
        }
        st.dirsize_queue.push(row);
    }
    out.flush().ok();
}

// Append new visible rows to the bounded walk queue.
pub fn start_next(st: &mut State) {
    if !st.dirsize_queue.is_empty() {
        let rows = st
            .dirsize_queue
            .drain(..)
            .filter(|&row| row < st.listing.len() && st.listing.is_dir(row))
            .map(|row| {
                let path = st.listing.path(&st.base, row);
                let seed = st.settled.take_dirty(&path);
                (row, path, seed)
            })
            .collect();
        st.dirsize_worker.submit_seeded(rows, DirSizeMode::Size);
    }
    if !st.dircount_queue.is_empty() {
        let rows = st
            .dircount_queue
            .drain(..)
            .filter(|&row| row < st.listing.len() && st.listing.is_dir(row))
            .map(|row| (row, st.listing.path(&st.base, row), st.dircounts.get(row)))
            .collect();
        st.dirsize_worker.submit_counts(rows, st.dircount_mode);
    }
}

// Reuse the initial window's metadata when attaching fresh sizes on the backend loop.
pub fn seed_watched(st: &mut State, start: usize, metas: &[super::meta::Meta]) {
    let has_settled = !st.settled.is_empty();
    if !has_settled && st.dirsizes.is_empty() {
        return;
    }
    for (row, meta) in (start..st.listing.len()).zip(metas) {
        if has_settled
            && st.listing.is_dir(row)
            && meta.mode & super::meta::S_IFMT == libc::S_IFDIR
            && let Some(ino) = meta.ino
            && let Some(bytes) = st
                .settled
                .get_listed(&st.listing.path(&st.base, row), (meta.dev, ino))
        {
            st.dirsizes.insert(row, CachedSize::Watched(bytes));
        } else if matches!(st.dirsizes.get(&row), Some(CachedSize::Watched(_))) {
            // The order can carry a watched answer that expired before the rows landed.
            st.dirsizes.remove(&row);
        }
    }
}

// corner: a folder the sort budget cut off seeds nothing, so the worker still walks it properly.
pub fn seed_answered(st: &mut State, sized: &[Option<super::dirsize::SortSize>]) {
    for (row, result) in sized.iter().enumerate() {
        if let Some(answer) = result.and_then(|result| result.cached) {
            st.dirsizes.insert(row, answer);
        }
    }
}

pub fn report_done(out: &mut impl Write, st: &mut State, done: Done) {
    if !st.dirsize_worker.accept(&done) {
        return;
    }
    let result = done.result;
    if done.mode.is_items() {
        if done.mode != st.dircount_mode {
            return;
        }
        let answer = DirCount {
            items: result.bytes,
            partial: result.partial,
        };
        if !answer.partial
            && let Some(stamp) = done.count_stamp
        {
            st.dircounts.insert(
                done.row,
                CachedCount {
                    count: answer,
                    stamp,
                },
            );
        } else {
            st.dircounts.remove(done.row);
        }
        writeln!(
            out,
            "{}",
            super::rowguard::stamped(
                dircounted_line(done.row, answer.items, answer.partial, done.ms),
                st.generation
            )
        )
        .ok();
        out.flush().ok();
        return;
    }
    let answer = if result.partial {
        CachedSize::WorkerFloor(result.bytes)
    } else if done.row < st.listing.len()
        && st
            .settled
            .settle(st.listing.path(&st.base, done.row), result.bytes, done.pins)
    {
        CachedSize::Watched(result.bytes)
    } else {
        CachedSize::WorkerUnpinned(result.bytes)
    };
    st.dirsizes.insert(done.row, answer);
    crate::backend::answersizes::learn(st, done.row, result);
    writeln!(
        out,
        "{}",
        super::rowguard::stamped(
            dirsized_line(done.row, result.bytes, result.partial, done.ms),
            st.generation
        )
    )
    .ok();
    out.flush().ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::events::channel;
    use crate::backend::{events::Event, testdir::TestDir};
    use std::path::PathBuf;
    use std::time::Duration;

    #[test]
    fn fx400_selective_cancel_preserves_other_queued_rows_and_finished_facts() {
        let sandbox = TestDir::new("dirsize-selective-queue");
        let (events, _rx) = channel();
        let mut st = state(sandbox.path().to_path_buf(), events);
        st.generation = 3;
        st.dirsize_queue = vec![0, 1, 0];
        st.dirsizes.insert(0, CachedSize::Unpinned(17));
        cancel(
            &mut st,
            &[0],
            r#"{"c":"dirsizecancel","listing":2,"rows":[0]}"#,
        );
        assert_eq!(
            st.dirsize_queue,
            [0, 1, 0],
            "stale numbering cannot cancel current work"
        );
        cancel(
            &mut st,
            &[0],
            r#"{"c":"dirsizecancel","listing":3,"rows":[0]}"#,
        );
        assert_eq!(st.dirsize_queue, [1]);
        assert_eq!(st.dirsizes.get(&0), Some(&CachedSize::Unpinned(17)));
        assert!(current(&st, r#"{"c":"dirsize"}"#));
        assert!(!current(&st, r#"{"c":"dirsize","listing":2}"#));
        cancel(&mut st, &[], r#"{"c":"dirsizecancel"}"#);
        assert!(st.dirsize_queue.is_empty());
    }

    #[test]
    fn fx400_cached_answers_carry_their_listing_identity() {
        let sandbox = TestDir::new("dirsize-stamp");
        let (events, _rx) = channel();
        let mut st = state(sandbox.path().to_path_buf(), events);
        st.generation = 8;
        st.dirsizes.insert(0, CachedSize::Unpinned(42));
        let mut out = Vec::new();
        queue_dirsizes(&mut out, &mut st, &[0]);
        let line = String::from_utf8(out).unwrap();
        assert_eq!(crate::json::field_usize(&line, "listing"), Some(8));
        assert_eq!(crate::json::field_usize(&line, "bytes"), Some(42));
    }

    fn state(base: PathBuf, events: crate::backend::events::Sender<Event>) -> State {
        let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events));
        st.base = base;
        st.generation = 0;
        st.listing.push("a", true);
        st.listing.push("b", true);
        st.listing.push("file", false);
        st
    }

    #[test]
    fn a_floor_is_not_seeded_so_the_worker_still_walks_that_folder() {
        use crate::backend::dirsize::{DirSize, SortSize};
        let sandbox = TestDir::new("dirsize-seed");
        sandbox.dir("a");
        sandbox.dir("b");
        let (events, _rx) = channel();
        let mut st = state(sandbox.path().to_path_buf(), events);
        let sized = vec![
            Some(SortSize::walked(DirSize {
                bytes: 40,
                partial: false,
            })),
            Some(SortSize::walked(DirSize {
                bytes: 9,
                partial: true,
            })),
            None,
        ];
        seed_answered(&mut st, &sized);
        assert_eq!(
            st.dirsizes.get(&0),
            Some(&CachedSize::Unpinned(40)),
            "a completed walk answers from the cache"
        );
        assert_eq!(
            st.dirsizes.get(&1),
            None,
            "a floor seeds nothing, so the worker walks that row"
        );
        assert_eq!(st.dirsizes.get(&2), None, "a file row seeds nothing");
        assert_eq!(st.dirsizes.len(), 1);
    }

    #[test]
    fn rows_do_not_send_a_watched_sort_answer_after_its_pins_expire() {
        let sandbox = TestDir::new("dirsize-inline-expired-sort-answer");
        sandbox.dir("a");
        let (events, _rx) = channel();
        let mut st = state(sandbox.path().to_path_buf(), events);
        let (metas, _) = crate::backend::meta::stat_range(&st.base, &st.listing, 0, 1);
        st.dirsizes.insert(0, CachedSize::Watched(17));

        seed_watched(&mut st, 0, &metas);

        assert!(!st.dirsizes.contains_key(&0));
    }

    #[test]
    fn start_next_drains_unique_current_directories_into_one_batch() {
        let sandbox = TestDir::new("dirsize-queue");
        sandbox.dir("a");
        sandbox.dir("b");
        let (events, rx) = channel();
        let mut st = state(sandbox.path().to_path_buf(), events);
        st.dirsize_queue.extend([0, 0, 1, 2]);
        start_next(&mut st);
        assert!(st.dirsize_queue.is_empty());
        assert!(st.dirsize_worker.busy());

        let mut out = Vec::new();
        let mut rows = Vec::new();
        for index in 0..2 {
            let Event::DirSize(done) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
                panic!()
            };
            rows.push(done.row);
            report_done(&mut out, &mut st, done);
            assert_eq!(st.dirsize_worker.busy(), index == 0);
        }
        rows.sort_unstable();
        assert_eq!(rows, [0, 1]);
        assert_eq!(st.dirsizes.len(), 2);
    }
}
