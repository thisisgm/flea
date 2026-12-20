use super::{Index, Path};
use crate::backend::{
    dirsizeworker,
    events::{self, Event},
    mime::Db,
    picker::FileFilter,
    searchjobs::Gate,
    searchreq,
    searchsession::Session,
    searchwalk,
    searchwatch::Watch,
    state::{State, Tables},
    testdir::TestDir,
    thumbs::Pool,
    windowreq::{self, search_links},
};
use std::{
    collections::VecDeque,
    os::unix::fs::symlink,
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

fn names(index: &Index) -> Vec<String> {
    let mut names: Vec<_> = (0..index.len()).map(|row| index.path(row)).collect();
    names.sort();
    names
}

fn walk(root: &Path, options: &str) -> Index {
    let mut index = Index::new();
    index.picker_filter = Some((
        FileFilter::from_line(options).unwrap(),
        Arc::new(Db::load()),
    ));
    let index = Mutex::new(index);
    searchwalk::fill(
        &index,
        root,
        false,
        false,
        "",
        &searchwalk::WalkProbes::new(),
    );
    index.into_inner().unwrap()
}

fn refresh(root: &TestDir, index: &mut Index, update: impl FnOnce()) {
    let (events, _) = crate::backend::events::channel();
    let watch = Watch::new(root.path(), false, events);
    assert!(watch.core.arm_local(Path::new(""), ""));
    update();
    watch.core.flush();
    let changes = watch.core.drain();
    assert!(!changes.failed);
    assert_eq!(changes.dirs.len(), 1);
    for rel in changes.dirs {
        assert!(index.patch_watched(root.path(), &rel, false, "", Some(&watch.core)));
    }
}

#[test]
fn search_picker_watched_refresh_keeps_the_type_glob() {
    let root = TestDir::new("picker-search-glob");
    root.file("existing.png", "");
    root.file("excluded.txt", "");
    let mut index = walk(root.path(), r#"{"pickerGlobs":["*.png"]}"#);
    assert_eq!(names(&index), ["existing.png"]);
    refresh(&root, &mut index, || {
        root.file("new.png", "");
    });
    assert_eq!(names(&index), ["existing.png", "new.png"]);
}

#[test]
fn search_picker_watched_folder_refresh_keeps_folders_and_nonrecursive_links() {
    let root = TestDir::new("picker-search-folders");
    let outside = TestDir::new("picker-search-link-target");
    outside.dir("link-nested");
    root.dir("link-existing");
    root.file("excluded.txt", "");
    symlink(outside.path(), root.join("link-folder")).unwrap();
    symlink("excluded.txt", root.join("link-file")).unwrap();
    symlink("missing", root.join("link-dangling")).unwrap();

    let (events, received) = events::channel();
    let tables = Tables::load();
    let pool = Pool::idle();
    let mut state = State::new(dirsizeworker::Worker::new(events.clone()));
    let scope = root.path().to_str().unwrap();
    let mut session = Session::open_async_inner(
        scope,
        scope,
        false,
        events.clone(),
        Arc::new(searchwalk::WalkProbes::new()),
        Some((
            FileFilter::from_line(r#"{"pickerDirectories":true}"#).unwrap(),
            Arc::clone(&tables.mime),
        )),
    );
    session.join_walk();

    let expected = ["link-dangling", "link-existing", "link-file", "link-folder"];
    assert_eq!(names(&session.index.lock().unwrap()), expected);
    let read = super::read_bounded(root.path(), "", true).unwrap().unwrap();
    assert_eq!(read.stats, 0, "a known d_type needs no stat");
    let answer = session.query(1, "link", 10).unwrap();
    assert_eq!(answer.total, expected.len());
    let index = Arc::clone(&session.index);
    let watch = Arc::clone(&session.watch.as_ref().unwrap().core);
    state.search_session = Some(session);
    let mut out = Vec::new();
    searchreq::emit_session_answer(&mut out, &mut state, &tables, &pool, &answer);
    let rendered = rows(&out);
    for (row, directory) in [
        ("link-dangling", false),
        ("link-existing", true),
        ("link-file", false),
        ("link-folder", true),
    ] {
        let found = rendered
            .iter()
            .find(|entry| entry.get("n").and_then(crate::jsondoc::Json::as_str) == Some(row))
            .unwrap();
        let d = found
            .get("d")
            .and_then(crate::jsondoc::Json::as_bool)
            .unwrap();
        let mode = match found.get("p").unwrap() {
            crate::jsondoc::Json::Num(n) => n.parse().unwrap(),
            _ => panic!("row mode"),
        };
        let icon = found
            .get("i")
            .and_then(crate::jsondoc::Json::as_str)
            .unwrap();
        assert_eq!(d, directory, "{row}");
        assert_eq!(
            flea::ui_logic_picker_listing::directory(d, mode, icon),
            directory,
            "{row}"
        );
    }

    // Park the target lookup after verifying the index lock is available on its worker.
    let (release, parked) = mpsc::channel();
    let parked = Mutex::new(parked);
    let (started, observed) = mpsc::channel();
    let checked_index = Arc::clone(&index);
    let probe = Arc::new(move |path: &Path| {
        if path.ends_with("link-folder") {
            started.send(checked_index.try_lock().is_ok()).unwrap();
            let _ = parked.lock().unwrap().recv_timeout(Duration::from_secs(10));
            true
        } else {
            path.is_dir()
        }
    });
    let begun = Instant::now();
    out.clear();
    search_links::with_probe(probe, || {
        searchreq::emit_session_answer(&mut out, &mut state, &tables, &pool, &answer);
        assert!(observed.recv_timeout(Duration::from_secs(5)).unwrap());
        let fallback = rows(&out)
            .into_iter()
            .find(|entry| {
                entry.get("n").and_then(crate::jsondoc::Json::as_str) == Some("link-folder")
            })
            .unwrap();
        assert_eq!(
            fallback.get("d").and_then(crate::jsondoc::Json::as_bool),
            Some(false)
        );

        let mut gate = Gate::default();
        let mut buffered = VecDeque::new();
        let mut route = |event, out: &mut Vec<u8>| {
            gate.route(
                event,
                &mut state,
                out,
                &tables,
                &pool,
                &events,
                &mut buffered,
                false,
            )
        };
        root.dir("link-new-folder");
        symlink(outside.path(), root.join("link-new-symlink")).unwrap();
        watch.flush();
        out.clear();
        let delta = next_event(&received, |event| matches!(event, Event::SearchDelta(_)));
        assert!(route(delta, &mut out).is_none());
        let ready = next_event(&received, |event| matches!(event, Event::SearchReady));
        assert!(route(ready, &mut out).is_none());
        assert_eq!(rows(&out).len(), 6);
        let read = super::read_bounded(root.path(), "", true).unwrap().unwrap();
        assert_eq!(read.stats, 0, "the watched read also needs no target stats");
        assert_eq!(
            names(&index.lock().unwrap()),
            [
                "link-dangling",
                "link-existing",
                "link-file",
                "link-folder",
                "link-new-folder",
                "link-new-symlink",
            ]
        );
        out.clear();
        let request =
            Event::Request(r#"{"c":"searchquery","query":"link-new","gen":2,"count":10}"#.into());
        assert!(route(request, &mut out).is_none());
        if out.is_empty() {
            let ready = next_event(&received, |event| matches!(event, Event::SearchReady));
            assert!(route(ready, &mut out).is_none());
        }
        assert_eq!(rows(&out).len(), 2);
        assert!(begun.elapsed() < Duration::from_secs(5));
    });
    release.send(()).unwrap();
}

fn rows(out: &[u8]) -> Vec<crate::jsondoc::Json> {
    std::str::from_utf8(out)
        .unwrap()
        .lines()
        .find_map(|line| {
            let doc = crate::jsondoc::parse(line).unwrap();
            doc.get("rows")
                .and_then(crate::jsondoc::Json::as_array)
                .map(<[_]>::to_vec)
        })
        .expect("a rows reply")
}

#[test]
fn search_window_links_leave_capacity_for_a_healthy_window() {
    let root = TestDir::new("picker-search-stalled-links");
    let outside = TestDir::new("picker-search-healthy-target");
    for index in 0..=16 {
        symlink(outside.path(), root.join(&format!("link-{index:02}"))).unwrap();
    }
    let (events, _) = events::channel();
    let tables = Tables::load();
    let pool = Pool::idle();
    let mut state = State::new(dirsizeworker::Worker::new(events.clone()));
    let scope = root.path().to_str().unwrap();
    let mut session = Session::open_async_inner(
        scope,
        scope,
        false,
        events,
        Arc::new(searchwalk::WalkProbes::new()),
        Some((
            FileFilter::from_line(r#"{"pickerDirectories":true}"#).unwrap(),
            Arc::clone(&tables.mime),
        )),
    );
    session.join_walk();
    let mut answer = session.query(1, "link", 17).unwrap();
    assert_eq!(answer.total, 17);
    assert_eq!(answer.rows[16].0, "link-16");
    answer.count = 4;
    state.search_session = Some(session);

    let (release, parked) = mpsc::channel::<()>();
    let parked = Mutex::new(parked);
    let (started, observed) = mpsc::channel();
    let probe = Arc::new(move |path: &Path| {
        started.send(path.to_owned()).unwrap();
        if !path.ends_with("link-16") {
            let _ = parked.lock().unwrap().recv();
        }
        path.is_dir()
    });
    search_links::with_probe_and_deadline(probe, Duration::from_millis(250), || {
        let mut out = Vec::new();
        let begun = Instant::now();
        searchreq::emit_session_answer(&mut out, &mut state, &tables, &pool, &answer);
        recv_n(&observed, 4, Duration::from_secs(5));
        assert_eq!(search_links::probe_counts(), (0, 4, 4));
        assert!(rows(&out)
            .iter()
            .all(|row| { row.get("d").and_then(crate::jsondoc::Json::as_bool) == Some(false) }));
        out.clear();
        search_links::with_deadline(Duration::from_secs(5), || {
            windowreq::write_window(&mut out, &mut state, 16, 1, &tables);
        });
        assert!(observed
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .ends_with("link-16"));
        assert_eq!(
            rows(&out)[0]
                .get("d")
                .and_then(crate::jsondoc::Json::as_bool),
            Some(true)
        );
        assert!(begun.elapsed() < Duration::from_secs(5));
        out.clear();
        windowreq::write_window(&mut out, &mut state, 0, 4, &tables);
        assert!(
            observed.try_recv().is_err(),
            "stalled targets stay quarantined"
        );

        wait_probe_counts((0, 4, 4), "healthy worker must free its slot");
        for start in [4, 8, 12] {
            out.clear();
            windowreq::write_window(&mut out, &mut state, start, 4, &tables);
            recv_n(&observed, 4, Duration::from_secs(5));
        }
        assert_eq!(search_links::probe_counts(), (0, 16, 16));
        out.clear();
        windowreq::write_window(&mut out, &mut state, 16, 1, &tables);
        assert!(
            observed.try_recv().is_err(),
            "all probe threads are occupied"
        );
        assert_eq!(
            rows(&out)[0]
                .get("d")
                .and_then(crate::jsondoc::Json::as_bool),
            Some(false)
        );

        drop(release);
        wait_probe_counts((0, 0, 0), "released workers must free their slots");
        out.clear();
        search_links::with_deadline(Duration::from_secs(5), || {
            windowreq::write_window(&mut out, &mut state, 0, 1, &tables);
        });
        assert!(observed
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .ends_with("link-00"));
        assert_eq!(
            rows(&out)[0]
                .get("d")
                .and_then(crate::jsondoc::Json::as_bool),
            Some(true)
        );
    });
}

fn wait_probe_counts(expected: (usize, usize, usize), message: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while search_links::probe_counts() != expected {
        assert!(Instant::now() < deadline, "{message}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn recv_n<T>(received: &mpsc::Receiver<T>, count: usize, limit: Duration) {
    for _ in 0..count {
        received
            .recv_timeout(limit)
            .expect("probe message within the bound");
    }
    assert!(received.try_recv().is_err(), "an extra probe message arrived");
}

fn next_event(received: &mpsc::Receiver<Event>, wanted: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let event = received
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("a search event within the bound");
        if wanted(&event) {
            return event;
        }
    }
}
