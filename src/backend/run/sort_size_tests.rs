use super::*;
use crate::backend::{
    dirsize::{CachedSize, DirSize},
    dirsizewatch::{walk_watched, TreeWatch},
};

type Exchange<'a> = dyn FnMut(&str, &mut State) -> String + 'a;

fn with_sort_backend(
    dir: &TestDir,
    test: impl FnOnce(&mut State, &mut Exchange<'_>, std::sync::mpsc::Receiver<Event>),
) {
    let tb = Tables::load();
    let (events, events_rx) = crate::backend::events::channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::with_walk(
        events.clone(),
        |_, _| DirSize {
            bytes: 90_000,
            partial: true,
        },
    ));
    let cache = Cache::at(dir.join("cache"));
    let (results, _done) = channel();
    let pool = Pool::new(
        1,
        results,
        dir.join("cache"),
        Arc::clone(&tb.aliases),
        Arc::clone(&tb.thumbs),
    );
    let mut ops = Ops::new(channel().0);
    let mut flash = flashslot::Ctx::new(channel().0);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = crate::backend::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let mut exchange = |line: &str, st: &mut State| {
        let mut out = Vec::new();
        assert!(
            handle_line(
                line,
                &mut out,
                st,
                RequestContext {
                    tb: &tb,
                    pool: &pool,
                    cache: &cache,
                    ops: &mut ops,
                    flash: &mut flash,
                    watch: &mut watch,
                    peeks: &mut peeks,
                    fsinfo: &mut fsinfo,
                    poller: &poller,
                    loop_tx: &events,
                    gate: &mut gate,
                }
            ) == Control::Continue
        );
        String::from_utf8(out).unwrap()
    };
    test(&mut st, &mut exchange, events_rx);
}

#[test]
fn size_resort_recaches_watched_and_worker_sizes_at_their_new_rows() {
    let dir = TestDir::new("size-resort-cache");
    let base = dir.dir("files");
    let watched = dir.dir("files/watched");
    let worker = dir.dir("files/worker");
    dir.file("files/tiny", "t");
    with_sort_backend(&dir, |st, exchange, events_rx| {
        let list = format!(r#"{{"c":"list","path":"{}","first":3}}"#, base.display());
        exchange(&list, st);
        let (size, pins) = walk_watched(
            &watched,
            Instant::now() + Duration::from_secs(5),
            &|| false,
            &TreeWatch::new(),
        );
        assert!(!size.partial && pins.fresh());
        // Distinct supplied sizes make a fallback to the directories' entry or current walked sizes observable.
        st.settled.settle(watched.clone(), 60_000, pins);
        let worker_row = st.listing.index_of(&base, &worker).unwrap();
        exchange(&format!(r#"{{"c":"dirsize","rows":[{worker_row}]}}"#), st);
        start_next(st);
        let deadline = Instant::now() + Duration::from_secs(5);
        let done = loop {
            if let Event::DirSize(done) = events_rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                break done;
            }
        };
        report_dirsize(&mut Vec::new(), st, done);
        let sort = format!(
            r#"{{"c":"sort","by":"size","desc":true,"anchor":"{}","first":1}}"#,
            watched.display()
        );
        for _ in 0..2 {
            let reply = exchange(&sort, st);
            let mut lines = reply.lines();
            assert_eq!(
                crate::json::field_usize(lines.next().unwrap(), "anchorIndex"),
                Some(1)
            );
            let rows = flea::protocol::parse_reply(lines.next().unwrap()).unwrap();
            let flea::protocol::Reply::Rows { rows, start, .. } = rows else {
                panic!("sort must carry its anchor window")
            };
            assert_eq!((start, rows[0].name.as_str()), (1, "watched"));
            assert_eq!(
                (st.listing.name(0), st.listing.name(1)),
                ("worker", "watched")
            );
            let sizes = exchange(r#"{"c":"dirsize","rows":[0,1]}"#, st);
            let mut answers = sizes
                .lines()
                .map(|line| crate::jsondoc::parse(line).unwrap());
            let worker_answer = answers.next().unwrap();
            let watched_answer = answers.next().unwrap();
            assert_eq!(
                worker_answer.get("bytes").and_then(|n| n.as_f64()),
                Some(90_000.0)
            );
            assert_eq!(
                worker_answer.get("partial").and_then(|n| n.as_bool()),
                Some(true)
            );
            assert_eq!(
                watched_answer.get("bytes").and_then(|n| n.as_f64()),
                Some(60_000.0)
            );
            assert_eq!(
                watched_answer.get("partial").and_then(|n| n.as_bool()),
                Some(false)
            );
            assert!(st.dirsize_queue.is_empty() && !st.dirsize_worker.busy());
        }
        let list = format!(
            r#"{{"c":"list","by":"size","desc":true,"path":"{}","first":3}}"#,
            base.display()
        );
        exchange(&list, st);
        assert_eq!(st.listing.name(0), "watched");
        assert_eq!(st.dirsizes.get(&0), Some(&CachedSize::Watched(60_000)));
    });
}

#[test]
fn explicit_size_sort_rewalks_unpinned_list_seeds_after_a_file_grows() {
    let dir = TestDir::new("size-resort-short-walk");
    let base = dir.dir("files");
    dir.dir("files/small");
    dir.dir("files/large");
    dir.file("files/small/data", "small");
    dir.file("files/large/data", &"l".repeat(16_384));
    with_sort_backend(&dir, |st, exchange, _| {
        let list = format!(
            r#"{{"c":"list","by":"size","desc":true,"path":"{}","first":2}}"#,
            base.display()
        );
        exchange(&list, st);
        assert_eq!(st.listing.name(1), "small");
        assert!(matches!(st.dirsizes.get(&1), Some(CachedSize::Unpinned(_))));
        dir.file("files/small/data", &"s".repeat(32_768));
        exchange(r#"{"c":"sort","by":"size","desc":false,"first":2}"#, st);
        assert_eq!((st.listing.name(0), st.listing.name(1)), ("large", "small"));
        assert!(
            matches!(st.dirsizes.get(&1), Some(CachedSize::Unpinned(bytes)) if (32_768..50_000).contains(bytes))
        );
    });
}

#[test]
fn outline_size_list_reuses_fresh_watches_and_resort_evicts_stale_descendants() {
    let dir = TestDir::new("size-resort-outline-watch");
    let base = dir.dir("files");
    let parent = dir.dir("files/open");
    let watched = dir.dir("files/open/child");
    dir.dir("files/open/other");
    dir.file("files/open/child/data", "old");
    dir.file("files/open/other/data", &"o".repeat(16_384));
    with_sort_backend(&dir, |st, exchange, _| {
        let watch = TreeWatch::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        let (_, observer) = walk_watched(&watched, deadline, &|| false, &watch);
        let (_, pins) = walk_watched(&watched, deadline, &|| false, &watch);
        assert!(observer.fresh());
        assert!(st.settled.settle(watched.clone(), 50_000, pins));
        st.outline.open.insert(parent);
        let list = format!(
            r#"{{"c":"list","by":"size","desc":true,"path":"{}","first":3}}"#,
            base.display()
        );
        exchange(&list, st);
        assert_eq!(st.listing.name(1), "open/child");
        assert_eq!(st.dirsizes.get(&1), Some(&CachedSize::Watched(50_000)));
        assert_eq!(st.settled.get(&watched), Some(50_000));
        exchange(&list, st);
        assert_eq!(st.settled.get(&watched), Some(50_000));
        assert_eq!(st.dirsizes.get(&1), Some(&CachedSize::Watched(50_000)));
        dir.file("files/open/child/data", &"c".repeat(32_768));
        let deadline = Instant::now() + Duration::from_secs(5);
        while observer.fresh() {
            assert!(
                Instant::now() < deadline,
                "the directory watch missed the write"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        exchange(r#"{"c":"sort","by":"size","desc":false,"first":3}"#, st);
        assert_eq!(
            (st.listing.name(1), st.listing.name(2)),
            ("open/other", "open/child")
        );
        assert!(
            matches!(st.dirsizes.get(&2), Some(CachedSize::Unpinned(bytes)) if (32_768..50_000).contains(bytes))
        );
        assert_eq!(st.settled.get(&watched), None);
    });
}

#[test]
fn folders_by_name_list_sends_inline_sizes_without_a_sort_snapshot() {
    let dir = TestDir::new("size-folders-by-name");
    let base = dir.dir("files");
    let child = dir.dir("files/child");
    dir.file("files/child/data", "child");
    with_sort_backend(&dir, |st, exchange, _| {
        let (_, pins) = walk_watched(
            &child,
            Instant::now() + Duration::from_secs(5),
            &|| false,
            &TreeWatch::new(),
        );
        assert!(st.settled.settle(child.clone(), 73, pins));
        let calls = crate::backend::dirsizewatch::SNAPSHOT_CALLS.get();
        let reply = exchange(
            &format!(
                r#"{{"c":"list","path":"{}","by":"size","foldersByName":true,"first":1}}"#,
                base.display()
            ),
            st,
        );
        assert_eq!(crate::backend::dirsizewatch::SNAPSHOT_CALLS.get(), calls);
        assert_eq!(st.listing.name(0), "child");
        assert_eq!(st.settled.get(&child), Some(73));
        assert_eq!(st.dirsizes.get(&0), Some(&CachedSize::Watched(73)));
        let rows = reply.lines().last().unwrap();
        assert!(rows.contains(r#""z":[[0,73]]"#), "{rows}");
    });
}

#[test]
fn silent_size_sort_keeps_a_complete_unpinnable_worker_answer_at_cutoff() {
    let dir = TestDir::new("size-sort-hard-link");
    let base = dir.dir("files");
    let first = dir.dir("files/a");
    let larger = dir.dir("files/b");
    dir.file("files/a/data", &"a".repeat(40_000));
    dir.file("shared", &"b".repeat(90_000));
    std::fs::hard_link(dir.join("shared"), larger.join("data")).unwrap();
    with_sort_backend(&dir, |st, exchange, events_rx| {
        let list = format!(r#"{{"c":"list","path":"{}","first":2}}"#, base.display());
        exchange(&list, st);
        let watch = TreeWatch::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        let (small, small_pins) = walk_watched(&first, deadline, &|| false, &watch);
        let (complete, pins) = walk_watched(&larger, deadline, &|| false, &watch);
        assert!(!complete.partial && complete.bytes > small.bytes && !pins.fresh());
        assert!(st.settled.settle(first, small.bytes, small_pins));

        let explicit = r#"{"c":"sort","by":"size","desc":true,"foldersFirst":false,"first":2}"#;
        crate::backend::dirsize::EXPIRE_SORT_WALK.set(true);
        exchange(explicit, st);
        assert_eq!((st.listing.name(0), st.listing.name(1)), ("a", "b"));
        exchange(r#"{"c":"dirsize","rows":[1]}"#, st);
        start_next(st);
        let mut done = loop {
            if let Event::DirSize(done) = events_rx.recv_timeout(Duration::from_secs(5)).unwrap() {
                break done;
            }
        };
        done.result = complete;
        done.pins = pins;
        let mut answer = Vec::new();
        report_dirsize(&mut answer, st, done);
        let answer = crate::jsondoc::parse(std::str::from_utf8(&answer).unwrap().trim()).unwrap();
        assert_eq!(
            answer.get("partial").and_then(|value| value.as_bool()),
            Some(false)
        );
        let cached = CachedSize::WorkerUnpinned(complete.bytes);
        assert_eq!(st.dirsizes.get(&1), Some(&cached));
        assert_eq!(st.settled.get(&larger), None);
        assert!(!st.sort_sizes(false).contains_key(&larger));
        assert_eq!(st.sort_sizes(true).get(&larger), Some(&cached));
        for _ in 0..2 {
            let reply = exchange(
                r#"{"c":"sort","by":"size","desc":true,"foldersFirst":false,"settle":true,"first":2}"#,
                st,
            );
            assert!(reply.contains(r#""t":"rows""#));
            assert_eq!((st.listing.name(0), st.listing.name(1)), ("b", "a"));
            assert_eq!(st.dirsizes.get(&0), Some(&cached));
            assert_eq!(st.settled.get(&larger), None);
        }
        exchange(explicit, st);
        crate::backend::dirsize::EXPIRE_SORT_WALK.set(false);
        assert_eq!((st.listing.name(0), st.listing.name(1)), ("a", "b"));
    });
}

#[test]
fn a_relist_by_size_walks_only_what_changed_and_orders_a_deep_change_at_once() {
    let dir = TestDir::new("size-relist-watched");
    let base = dir.dir("files");
    for (name, bytes) in [("small", 10), ("large", 16_384)] {
        dir.dir(&format!("files/{name}"));
        dir.file(&format!("files/{name}/data"), &"x".repeat(bytes));
    }
    dir.file("outside", "x");
    with_sort_backend(&dir, |st, exchange, _| {
        let list = format!(
            r#"{{"c":"list","by":"size","desc":true,"path":"{}","first":3}}"#,
            base.display()
        );
        let order = |st: &State| -> Vec<String> {
            let rows = 0..st.listing.len();
            rows.map(|row| st.listing.name(row).to_owned()).collect()
        };
        exchange(&list, st);
        assert!(st.settled.is_empty(), "a first visit arms no watch");
        exchange(&list, st);
        assert_eq!(st.settled.len(), 2, "every folder is watched, drawn or not");
        exchange(&list, st);
        assert_eq!(order(st), ["large", "small"]);
        let answer = st.dirsizes.get(&0);
        assert!(
            matches!(answer, Some(CachedSize::Watched(_))),
            "no walk: {answer:?}"
        );
        // Growing a file in place changes no folder's own entry, only its watch.
        dir.file("files/small/data", &"s".repeat(32_768));
        let deadline = Instant::now() + Duration::from_secs(5);
        while st.settled.get(&base.join("small")).is_some() {
            assert!(Instant::now() < deadline, "the watch missed the write");
            std::thread::sleep(Duration::from_millis(5));
        }
        // A loaded box can take long enough over the first walk to put off arming the next.
        st.size_arming = Default::default();
        exchange(&list, st);
        assert_eq!(order(st), ["small", "large"]);
        assert_eq!(st.settled.len(), 2, "the changed folder is watched again");
        // A file named outside the tree can grow with no event inside it, so it is walked every time.
        std::fs::hard_link(dir.join("outside"), base.join("large/link")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while st.settled.get(&base.join("large")).is_some() {
            assert!(Instant::now() < deadline, "the watch missed the hard link");
            std::thread::sleep(Duration::from_millis(5));
        }
        st.size_arming = Default::default();
        exchange(&list, st);
        exchange(&list, st);
        assert_eq!(st.settled.len(), 1);
        dir.file("outside", &"l".repeat(65_536));
        exchange(&list, st);
        assert_eq!(order(st), ["large", "small"]);
    });
}
