use super::*;
use crate::backend::testdir::TestDir;
use std::sync::mpsc;

fn warm_fixture(tag: &str) -> (TestDir, PathBuf, PathBuf) {
    let fixture = TestDir::new(tag);
    let path = fixture.file("warm.html", "first\nsecond\n");
    let key = htmlcache::key(&path, &path.metadata().unwrap(), 300, 600);
    let png = fixture.join(&format!("{key}.png"));
    std::fs::write(
        &png,
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x01\x2c\x00\x00\x02\x58",
    )
    .unwrap();
    std::fs::write(
        htmldeps::sidecar(&png),
        r#"{"version":1,"dependencies":[]}"#,
    )
    .unwrap();
    (fixture, path, png)
}

fn job(slot: &str, token: usize, path: &Path) -> (Job, mpsc::Receiver<OpMsg>) {
    let (tx, rx) = mpsc::channel();
    let ask = Ask::parse(&format!(
        r#"{{"slot":"{slot}","token":{token},"path":"{}","width":300,"height":600}}"#,
        escape(&path.exact_text())
    ));
    (Job::new(ask, tx), rx)
}

#[test]
fn warm_html_in_both_slots_replies_before_discovery_completes() {
    let (fixture, path, png) = warm_fixture("html-warm-during-probe");
    let cache = htmlqml::ProgramCache::default();
    let (cold, cold_rx) = job("look", 1, &fixture.file("cold.html", "cold"));
    let Lookup::Probe(probe) = cache.lookup(cold, Instant::now()) else {
        panic!("cold job must reserve discovery");
    };
    std::thread::scope(|scope| {
        let (_, pending) = probe.run(Instant::now, || {
            let (look, look_rx) = job("look", 2, &path);
            let mut worker = None;
            assert!(cache.queue_check(look, |w| worker = Some(w)).is_none());
            let (column, column_rx) = job("column", 3, &path);
            assert!(cache
                .queue_check(column, |_| panic!("second worker"))
                .is_none());
            let (cancelled, cancelled_rx) = job("cancel-check", 4, &path);
            assert!(cache
                .queue_check(cancelled, |_| panic!("second worker"))
                .is_none());
            let (cancel, _) = job("cancel-check", 5, &path);
            cache.cancel(&cancel);
            cancel.ticket.discard();
            assert!(matches!(
                cancelled_rx.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));
            assert!(matches!(
                cold_rx.try_recv(),
                Err(mpsc::TryRecvError::Disconnected)
            ));

            scope.spawn(|| worker.unwrap().run(|| fixture.path().into()));
            for (token, rx) in [(2, look_rx), (3, column_rx)] {
                assert!(matches!(
                    rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                    OpMsg::Meta { line }
                        if line.contains(&format!(r#""token":{token},"state":"ready""#))
                        && line.contains(&escape(&png.exact_text()))
                        && line.contains(r#""total":2"#)
                ));
            }
            None
        });
        assert!(pending.0.is_empty());
    });
}

#[test]
fn publication_resumes_both_slots_while_a_stale_cache_check_is_blocked() {
    let (fixture, path, png) = warm_fixture("html-warm-after-discovery");
    let cache = htmlqml::ProgramCache::default();
    let (cold, _) = job("html-stalled-look", 1, &path);
    let Lookup::Probe(probe) = cache.lookup(cold, Instant::now()) else {
        panic!("cold job must reserve discovery");
    };
    let (stale, stale_rx) = job("html-stalled-column", 2, &path);
    let timeout = Duration::from_secs(5);

    std::thread::scope(|scope| {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let fixture = &fixture;
        assert!(cache
            .queue_check(stale, |worker| {
                scope.spawn(move || {
                    worker.run(|| {
                        let _ = entered_tx.send(());
                        let _ = release_rx.recv();
                        fixture.path().into()
                    });
                });
            })
            .is_none());
        entered_rx.recv_timeout(timeout).unwrap();

        let replies =
            [("html-stalled-column", 3), ("html-stalled-look", 4)].map(|(slot, token)| {
                let (warm, rx) = job(slot, token, &path);
                assert!(cache
                    .queue_check(warm, |_| panic!("second worker"))
                    .is_none());
                assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
                (slot, token, rx)
            });
        let (qml, pending) = probe.run(Instant::now, || None);
        assert!(qml.is_none());
        pending.resume(qml, |job, qml| {
            let renderer = Renderer::Resolved(qml.map(Path::to_path_buf));
            scope.spawn(move || job.run(renderer, || fixture.path().into()));
        });

        for (slot, token, rx) in replies {
            let OpMsg::Meta { line } = rx.recv_timeout(timeout).unwrap_or_else(|error| {
                panic!("{slot} must reply before the stale lookup is released: {error}")
            }) else {
                panic!("expected HTML reply for {slot}");
            };
            let ask = Ask::parse(&format!(
                r#"{{"slot":"{slot}","token":{token},"width":300}}"#
            ));
            assert_eq!(line, reply(&ask, "ready", &png.exact_text(), 2, ""));
        }
        assert!(matches!(
            stale_rx.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        release_tx.send(()).unwrap();
    });
    assert!(matches!(
        stale_rx.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
}

#[test]
fn an_unwinding_discovery_releases_the_slot_and_retry_reservation() {
    let cache = htmlqml::ProgramCache::default();
    let missing = Path::new("");
    let (cold, cold_rx) = job("html-probe-panic", 1, missing);
    let Lookup::Probe(probe) = cache.lookup(cold, Instant::now()) else {
        panic!("expected discovery reservation");
    };
    let (queued, queued_rx) = job("html-probe-panic-queued", 2, missing);
    let mut worker = None;
    assert!(cache.queue_check(queued, |w| worker = Some(w)).is_none());
    let result = std::panic::catch_unwind(|| {
        probe.run(Instant::now, || panic!("injected discovery panic"));
    });
    assert!(result.is_err());
    for (token, rx) in [(1, cold_rx), (2, queued_rx)] {
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            OpMsg::Meta { line } if line.contains(&format!(r#""token":{token},"state":"failed""#))
        ));
    }
    drop(worker);
    let (retry, _) = job("html-probe-panic", 3, missing);
    assert!(matches!(
        cache.lookup(retry, Instant::now() + Duration::from_secs(30)),
        Lookup::Probe(_)
    ));
}
