use super::*;
use crate::backend::{
    dirsize::DirSize,
    dirsizewatch::{walk_watched, TreeWatch},
};

#[test]
fn size_resort_recaches_watched_and_worker_sizes_at_their_new_rows() {
    let dir = TestDir::new("size-resort-cache");
    let base = dir.dir("files");
    let watched = dir.dir("files/watched");
    let worker = dir.dir("files/worker");
    dir.file("files/tiny", "t");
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
    let list = format!(r#"{{"c":"list","path":"{}","first":3}}"#, base.display());
    exchange(&list, &mut st);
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
    exchange(
        &format!(r#"{{"c":"dirsize","rows":[{worker_row}]}}"#),
        &mut st,
    );
    start_next(&mut st);
    let deadline = Instant::now() + Duration::from_secs(5);
    let done = loop {
        if let Event::DirSize(done) = events_rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            break done;
        }
    };
    report_dirsize(&mut Vec::new(), &mut st, done);
    let sort = format!(
        r#"{{"c":"sort","by":"size","desc":true,"anchor":"{}","first":1}}"#,
        watched.display()
    );
    for _ in 0..2 {
        let reply = exchange(&sort, &mut st);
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
        let sizes = exchange(r#"{"c":"dirsize","rows":[0,1]}"#, &mut st);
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
    exchange(&list, &mut st);
    assert_eq!(st.listing.name(0), "watched");
    assert_eq!(st.dirsizes.get(&0), Some(&(60_000, false)));
}
