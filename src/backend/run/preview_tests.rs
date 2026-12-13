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
