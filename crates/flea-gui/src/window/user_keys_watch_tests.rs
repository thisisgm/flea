use super::*;
use crate::dirwake::tests::scratch;
use async_channel::Receiver;
use std::{fs, os::unix::fs::PermissionsExt};

const FIRST: &str = "[[ctrlshift]]\nkey = \"K\"\naction = \"settings\"\n";
const SECOND: &str = "[[ctrlshift]]\nkey = \"L\"\naction = \"settings\"\n";
const QUIET: Duration = Duration::from_millis(50);
const GUARD: Duration = Duration::from_secs(5);

fn signal(
    changes: &Receiver<()>,
    within: Duration,
) -> Option<Result<(), async_channel::RecvError>> {
    futures_lite::future::block_on(futures_lite::future::or(
        async { Some(changes.recv().await) },
        async {
            async_io::Timer::after(within).await;
            None
        },
    ))
}

fn settle(changes: &Receiver<()>) {
    while let Some(Ok(())) = signal(changes, QUIET) {}
}

#[test]
fn keys_reload_on_creation_replace_chmod_and_delete_then_stop() {
    let fixture = scratch("user-keys");
    let dir = fixture.path().join("config/flea");
    let path = dir.join("keys.toml");
    let (watcher, changes) = watch_with_tick(&path, Duration::from_secs(3600));
    let watcher = watcher.expect("inotify setup");
    let (absent, _) = read(&path, None).unwrap();
    assert!(absent == Some(Stamp::Absent));

    fs::create_dir_all(&dir).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    fs::write(&path, FIRST).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    settle(&changes);
    let (first, keys) = read(&path, absent).unwrap();
    assert_eq!(keys.bindings, user::parse(FIRST).bindings);

    let edit = dir.join(".keys.toml.tmp");
    fs::write(&edit, SECOND).unwrap();
    fs::rename(&edit, &path).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    let (second, keys) = read(&path, first).unwrap();
    assert_eq!(keys.bindings, user::parse(SECOND).bindings);
    settle(&changes);

    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    let (locked, keys) = read(&path, second).unwrap();
    if fs::File::open(&path).is_err() {
        assert!(locked == Some(Stamp::Retry));
        assert!(keys.bindings.is_empty());
    }
    settle(&changes);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    let (repaired, keys) = read(&path, locked).unwrap();
    assert_eq!(keys.bindings, user::parse(SECOND).bindings);
    settle(&changes);

    fs::remove_file(&path).unwrap();
    assert_eq!(signal(&changes, GUARD), Some(Ok(())));
    let (deleted, keys) = read(&path, repaired).unwrap();
    assert!(deleted == Some(Stamp::Absent) && keys.bindings.is_empty());
    drop(watcher);
    let deadline = std::time::Instant::now() + GUARD;
    loop {
        match signal(
            &changes,
            deadline.saturating_duration_since(std::time::Instant::now()),
        ) {
            Some(Err(_)) => break,
            Some(Ok(())) => {}
            None => panic!("dropping the watcher did not close its channel"),
        }
    }
}
