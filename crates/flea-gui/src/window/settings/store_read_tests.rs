use super::{Update, Worker};
use crate::g2::device_rail::bfx_net_tests::Root;
use std::time::{Duration, Instant};

fn next(worker: &Worker) -> Update {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(update) = worker.updates.try_recv()
            && !matches!(update, Update::Compositor(_))
        {
            return update;
        }
        assert!(
            Instant::now() < until,
            "the live Settings store never answered"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_edit_right_after_start_reaches_the_settings_worker() {
    let root = crate::dirwake::tests::scratch("settings-start");
    let path = root.path().join("ui.json");
    let replacement = root.path().join("ui.next");
    std::fs::write(&path, r#"{"display":{"animations":true}}"#).unwrap();
    std::fs::write(&replacement, r#"{"display":{"animations":false}}"#).unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (arm_tx, arm_rx) = std::sync::mpsc::channel();
    let (read_tx, read_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    // Unreachable poll forces delivery through inotify rather than the fallback timer.
    let worker = Worker::at_with(
        path.clone(),
        root.path().join("no-flea"),
        Duration::from_secs(3600),
        move || {
            let _ = entered_tx.send(());
            let _ = arm_rx.recv_timeout(Duration::from_secs(5));
        },
        move || {
            let _ = read_tx.send(());
            let _ = resume_rx.recv_timeout(Duration::from_secs(5));
        },
    )
    .unwrap();
    // Worker::at_with returned before arm_tx fired, proving watch setup stays off the caller thread.
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("settings worker never reached watch setup");
    arm_tx.send(()).unwrap();
    let animations = || {
        let Update::Loaded {
            document,
            saved: false,
            ..
        } = next(&worker)
        else {
            panic!("the settings worker must load the edited document");
        };
        document
            .get("display")
            .and_then(|display| display.get("animations"))
            .cloned()
    };
    assert_eq!(animations(), Some(flea::jsondoc::Json::Bool(true)));
    read_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("settings worker never finished its first read");
    // Write while the worker is paused right after its first read so only an already-armed watch sees it.
    std::fs::rename(&replacement, &path).unwrap();
    resume_tx.send(()).unwrap();
    assert_eq!(animations(), Some(flea::jsondoc::Json::Bool(false)));
}

#[test]
fn a_seeded_worker_reads_only_a_file_that_changed_and_lands_every_queued_write_on_close() {
    let root = crate::dirwake::tests::scratch("settings-seeded");
    let store =
        || flea::uistore::Store::at(&root.path().join("state"), &root.path().join("config"));
    let patch = |text: &str| flea::jsondoc::parse(text).unwrap();
    store().update(&patch(r#"{"density":"tight"}"#)).unwrap();
    let (document, initial) = super::super::initial::Initial::read(&store());
    let density = |document: &flea::jsondoc::Json| {
        document
            .get("density")
            .and_then(|value| value.as_str())
            .map(str::to_owned)
    };
    assert_eq!(density(&document).as_deref(), Some("tight"));

    let stale = initial.clone();
    let (worker, landed) = Worker::seeded(store(), Some(initial)).unwrap();
    for (id, text) in [
        r#"{"density":"normal"}"#,
        r#"{"showGitStatus":true}"#,
        r#"{"addressBar":"path"}"#,
    ]
    .into_iter()
    .enumerate()
    {
        worker
            .writes
            .send((id as u64 + 1, patch(text), None))
            .unwrap();
    }
    // The window opened on this document, so the first word back is the first write's answer.
    let Update::Loaded {
        document,
        saved: true,
        through: 1,
    } = next(&worker)
    else {
        panic!("an unchanged seed must not be loaded again");
    };
    assert_eq!(density(&document).as_deref(), Some("normal"));
    // A closing window drops its reader before it waits, and the writes still queued land.
    let Worker { writes, updates } = worker;
    drop(updates);
    drop(writes);
    assert!(landed.wait(Instant::now() + Duration::from_secs(5)));
    let landed = store().read();
    assert_eq!(
        landed.get("showGitStatus"),
        Some(&flea::jsondoc::Json::Bool(true))
    );
    assert_eq!(
        landed.get("addressBar").and_then(|value| value.as_str()),
        Some("path")
    );

    // A file saved between the first read and the watch is loaded once.
    let (worker, _landed) = Worker::seeded(store(), Some(stale)).unwrap();
    let Update::Loaded {
        document,
        saved: false,
        ..
    } = next(&worker)
    else {
        panic!("a changed seed must be read again");
    };
    assert_eq!(density(&document).as_deref(), Some("normal"));
}

#[test]
fn fxuish2b_live_store_removal_reports_once_and_distinct_bad_bytes_report_then_recover() {
    let root = Root::new();
    let path = root.0.join("ui.json");
    let original = r#"{"places":{"favourites":[{"label":"Keep","path":"/keep"}]}}"#;
    std::fs::write(&path, original).unwrap();
    let worker = Worker::at(path.clone(), root.0.join("no-flea")).unwrap();
    assert!(matches!(next(&worker), Update::Loaded { saved: false, .. }));
    std::fs::rename(&path, root.0.join("retained.json")).unwrap();
    assert!(matches!(
        next(&worker),
        Update::Notice("settings.error.favourites_unread")
    ));
    let until = Instant::now() + Duration::from_millis(450);
    while Instant::now() < until {
        if let Ok(update) = worker.updates.try_recv() {
            assert!(
                matches!(update, Update::Compositor(_)),
                "one missing store must report only once"
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let replacement = root.0.join("ui.next");
    for bad in ["", "{malformed"] {
        std::fs::write(&replacement, bad).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        assert!(matches!(
            next(&worker),
            Update::Notice("settings.error.favourites_unread")
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
    }
    std::fs::write(&replacement, original).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    let Update::Loaded { document, .. } = next(&worker) else {
        panic!("valid state must recover")
    };
    assert_eq!(
        document
            .get("places")
            .and_then(|v| v.get("favourites"))
            .and_then(|v| v.as_array())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(root.0.join("retained.json")).unwrap(),
        original
    );
}
