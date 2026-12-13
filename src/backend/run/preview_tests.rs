use super::*;
use crate::{
    backend::testdir::TestDir,
    json::{escape, field_str},
};

#[test]
fn a_busy_peek_worker_skips_the_middle_child_and_leaves_the_window_loop_free() {
    let root = TestDir::new("peek-latest-window");
    let paths = [root.dir("first"), root.dir("middle"), root.dir("last")];
    let tb = Tables::load();
    let (events, replies) = crate::backend::events::channel();
    let (started, almost) = channel();
    let (go, blocked) = channel();
    let wait = Duration::from_secs(5);
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events.clone()));
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = crate::backend::watchpoll::Poller::new(events.clone());
    let mut gate = Gate::new(events.clone());
    let pool = Pool::lazy(1, &tb, root.dir("cache"), events.clone());
    let cache = Cache::at(root.dir("cache"));
    let (tx, _ops) = channel();
    let mut ops = Ops::new(tx);
    let (tx, _flashes) = channel();
    let mut flash = flashslot::Ctx::new(tx);
    let first = paths[0].to_str().unwrap().to_owned();
    peeks.scans = Some(mailbox::Worker::start(
        2,
        move |job: crate::backend::peek::worker::Job| {
            started.send(job.path.clone()).unwrap();
            if job.path == first {
                blocked.recv_timeout(wait).unwrap();
            }
            job.run();
        },
    ));
    let mut out = Vec::new();
    let mut request = |line: &str| {
        assert!(
            handle_line(
                line,
                &mut out,
                &mut st,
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
    };
    let peek = |path: &Path| {
        format!(
            r#"{{"c":"peek","path":"{}","first":4,"watch":true,"child":true}}"#,
            escape(path.to_str().unwrap())
        )
    };
    request(&format!(
        r#"{{"c":"list","path":"{}","first":4}}"#,
        escape(root.path().to_str().unwrap())
    ));
    request(&peek(&paths[0]));
    assert_eq!(
        almost.recv_timeout(wait).unwrap(),
        paths[0].to_str().unwrap()
    );
    request(&peek(&paths[1]));
    request(&peek(&paths[2]));
    request(r#"{"c":"window","start":1,"count":1}"#);
    let lines = String::from_utf8(out).unwrap();
    let mut lines = lines.lines().rev();
    assert_eq!(
        field_str(lines.next().unwrap(), "t").as_deref(),
        Some("rows")
    );
    let superseded = lines.next().unwrap();
    assert!(
        crate::json::field_bool(superseded, "superseded"),
        "{superseded}"
    );
    assert_eq!(field_str(superseded, "path").as_deref(), paths[1].to_str());
    go.send(()).unwrap();
    assert_eq!(
        almost.recv_timeout(wait).unwrap(),
        paths[2].to_str().unwrap()
    );
    let finished: Vec<_> = std::iter::from_fn(|| replies.recv_timeout(wait).ok())
        .filter_map(|event| match event {
            Event::PeekResult(line) => Some(line),
            _ => None,
        })
        .take(2)
        .collect();
    assert!(finished[0].contains(paths[0].to_str().unwrap()));
    assert!(finished[1].contains(paths[2].to_str().unwrap()));
}

#[test]
fn peek_bound_failure_answers_the_original_request_shape() {
    let dir = TestDir::new("peek-bound");
    let path = dir.path().to_str().unwrap();
    let body =
        format!("1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {path} rw - fuse.sshfs sshfs rw\n");
    let _body = crate::backend::iomount::test_hold_body(body);
    let _stuck = crate::backend::iomount::test_hold_stuck(dir.path().to_owned());
    let tb = Tables::load();
    let (tx, rx) = crate::backend::events::channel();
    crate::backend::peek::worker::Job {
        path: path.into(),
        first: 4,
        details: false,
        hidden: true,
        order: crate::backend::peek::Order::wire(false, Some("mtime"), true).unwrap(),
        focus: String::new(),
        watch: None,
        tx,
        mime: Arc::clone(&tb.mime),
        icons: Arc::clone(&tb.icons),
    }
    .run();
    let Event::PeekResult(line) = rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
        panic!("expected a peek result");
    };
    assert_eq!(field_str(&line, "path").as_deref(), Some(path));
    assert_eq!(field_str(&line, "by").as_deref(), Some("mtime"));
    assert!(crate::json::field_bool(&line, "failed"));
    assert!(crate::json::field_bool(&line, "hidden"));
    assert!(crate::json::field_bool(&line, "desc"));
    assert_eq!(crate::json::field_usize(&line, "first"), Some(4));
}

#[test]
fn buffered_peek_is_reported_after_quit_or_stdin_closure() {
    for quit in [Event::Request(r#"{"c":"quit"}"#.into()), Event::Closed] {
        let root = TestDir::new("buffered-peek-quit");
        let tb = Tables::load();
        let (events, rx) = crate::backend::events::channel();
        let (unused_tx, disconnected) = channel();
        drop(unused_tx);
        let wait = Duration::from_secs(5);
        let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events.clone()));
        let mut watch = Watch::start(events.clone());
        let mut peeks = PeekWatch::start(events.clone());
        let mut fsinfo = FsInfo::new(events.clone());
        let poller = crate::backend::watchpoll::Poller::new(events.clone());
        let mut gate = Gate::new(events.clone());
        let pool = Pool::lazy(1, &tb, root.dir("cache"), events.clone());
        let cache = Cache::at(root.dir("cache"));
        let (tx, _ops) = channel();
        let mut ops = Ops::new(tx);
        let (tx, _flashes) = channel();
        let mut flash = flashslot::Ctx::new(tx);
        let line = r#"{"t":"peeked","path":"/queued","rows":[]}"#;
        let mut buffered = VecDeque::from([quit, Event::PeekResult(line.into())]);
        st.peeks_out = 1;
        let mut out = Vec::new();
        assert!(
            dispatch(
                buffered.pop_front().unwrap(),
                &mut out,
                &mut st,
                &tb,
                &pool,
                &cache,
                &mut ops,
                &mut flash,
                &mut watch,
                &mut peeks,
                &mut fsinfo,
                &poller,
                &events,
                &mut gate,
            ) == Control::Quit
        );
        // The completion was already buffered; the real receiver has nothing to deliver.
        assert!(rx.recv_timeout(Duration::ZERO).is_err());
        let start = Instant::now();
        drain_buffered(
            &mut out,
            &mut st,
            &mut ops,
            &mut flash,
            (&disconnected, buffered),
            &pool,
            &cache,
        );
        assert!(start.elapsed() < wait);
        assert_eq!(st.peeks_out, 0);
        assert!(String::from_utf8(out)
            .unwrap()
            .lines()
            .any(|sent| sent == line));
    }
}
