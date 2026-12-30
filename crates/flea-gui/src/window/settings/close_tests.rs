//! A closing window's last writes: they land behind any read, and both writers share one bound.
use super::{super::initial::Initial, Landed, Update, Worker};
use crate::{backend::Backend, navigation::folder_state};
use flea::jsondoc::{parse, Json};
use gpui::TestAppContext;
use std::{
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};

const LONG: Duration = Duration::from_secs(5);
// Unreachable, so only inotify and the queue drive the worker.
const NO_POLL: Duration = Duration::from_secs(3600);

fn store(root: &Path) -> flea::uistore::Store {
    flea::uistore::Store::at(&root.join("state"), &root.join("config"))
}

fn spawn(
    root: &Path,
    seed: Initial,
    before_watch: impl FnOnce() + Send + 'static,
) -> (Worker, Landed) {
    Worker::spawn(
        store(root).file().to_owned(),
        root.join("no-flea"),
        NO_POLL,
        Some(store(root)),
        Some(seed),
        (before_watch, || {}),
    )
    .unwrap()
}

fn next(worker: &Worker) -> Update {
    let until = Instant::now() + LONG;
    loop {
        match worker.updates.try_recv() {
            Ok(Update::Compositor(_)) => {}
            Ok(update) => return update,
            Err(_) => {
                assert!(Instant::now() < until, "the settings worker never answered");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[test]
fn a_write_behind_a_reread_lands_after_the_window_stopped_listening() {
    let root = crate::dirwake::tests::scratch("settings-close-reread");
    let patch = |text: &str| parse(text).unwrap();
    store(root.path())
        .update(&patch(r#"{"density":"tight"}"#))
        .unwrap();
    let (_, stale) = Initial::read(&store(root.path()));
    // Another window's save makes the seed stale, so the worker reads before it takes the queued write.
    store(root.path())
        .update(&patch(r#"{"showGitStatus":true}"#))
        .unwrap();
    let (release, barrier) = mpsc::channel::<()>();
    let (worker, landed) = spawn(root.path(), stale, move || {
        let _ = barrier.recv_timeout(LONG);
    });
    let Worker { writes, updates } = worker;
    writes
        .send((1, patch(r#"{"addressBar":"path"}"#), None))
        .unwrap();
    drop(updates);
    drop(writes);
    release.send(()).unwrap();
    assert!(landed.wait(Instant::now() + LONG));
    let saved = store(root.path()).read();
    assert_eq!(
        saved.get("addressBar").and_then(Json::as_str),
        Some("path"),
        "the write queued behind the reread was dropped"
    );
    assert_eq!(saved.get("showGitStatus"), Some(&Json::Bool(true)));
    assert_eq!(saved.get("density").and_then(Json::as_str), Some("tight"));
}

#[test]
fn a_write_lands_when_the_launch_lock_notice_has_no_listener() {
    let root = crate::dirwake::tests::scratch("settings-close-lock");
    store(root.path())
        .update(&parse(r#"{"density":"tight"}"#).unwrap())
        .unwrap();
    let (_, seed) = Initial::read(&store(root.path()));
    let file = store(root.path()).file().with_file_name("ui.json.lock");
    let held = std::fs::File::open(file).unwrap();
    assert!(flea::uistore::try_lock_exclusive(&held).unwrap());
    // The worker reports the held lock before this hook, which then lets the lock go.
    let (worker, landed) = spawn(root.path(), seed, move || drop(held));
    let Worker { writes, updates } = worker;
    writes
        .send((1, parse(r#"{"addressBar":"path"}"#).unwrap(), None))
        .unwrap();
    drop(updates);
    drop(writes);
    assert!(landed.wait(Instant::now() + flea::uistore::LOCK_WAIT + LONG));
    assert_eq!(
        store(root.path())
            .read()
            .get("addressBar")
            .and_then(Json::as_str),
        Some("path"),
        "the write queued behind the lock notice was dropped"
    );
}

#[test]
fn a_broken_file_the_window_opened_on_is_reported_once() {
    for broken in ["", "{malformed", "[]"] {
        let root = crate::dirwake::tests::scratch("settings-broken-once");
        let path = store(root.path()).file().to_owned();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, broken).unwrap();
        let (_, seed) = Initial::read(&store(root.path()));
        assert!(seed.unreadable);
        // The same bytes under a new inode force one reread ahead of the queued write.
        let again = path.with_file_name("ui.next");
        std::fs::write(&again, broken).unwrap();
        std::fs::rename(&again, &path).unwrap();
        let (worker, _landed) = spawn(root.path(), seed, || {});
        worker
            .writes
            .send((1, parse(r#"{"density":"tight"}"#).unwrap(), None))
            .unwrap();
        assert!(matches!(
            next(&worker),
            Update::Notice("settings.error.unreadable")
        ));
        assert!(
            matches!(
                next(&worker),
                Update::Loaded {
                    saved: true,
                    through: 1,
                    ..
                }
            ),
            "{broken:?}: the unchanged broken file was reported twice"
        );
    }
}

#[gpui::test]
fn closing_waits_once_for_both_writers(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| crate::state::tests::shell_with(backend, cx));
    // Neither worker ever finishes, as when another process keeps the state lock.
    let (_writing, written) = mpsc::channel();
    shell.update(&mut cx, |shell, _| {
        *shell.panes[0].as_ref().unwrap().nav.writer.borrow_mut() = folder_state::Writer::stuck();
        shell.settings.landed = Some(Landed(written));
        let started = Instant::now();
        shell.finish_state_writes();
        let took = started.elapsed();
        assert!(
            took >= folder_state::CLOSE_WRITES
                && took < folder_state::CLOSE_WRITES + Duration::from_secs(1),
            "{took:?}"
        );
    });
}
