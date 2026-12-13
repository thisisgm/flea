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
    settle(&changes);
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

#[gpui::test]
fn mounted_keys_recover_from_one_failed_read_without_any_event(cx: &mut gpui::TestAppContext) {
    use super::super::super::user_keys_tests::{await_keys, mount_with};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    let fixture = scratch("user-keys-retry");
    let path = fixture.path().join("keys.toml");
    fs::write(&path, FIRST).unwrap();
    let first = Arc::new(AtomicBool::new(true));
    let (shell, cx) = mount_with(cx, path, |shell, window, cx| {
        shell.follow_user_keys_with(window, cx, move |path, last| {
            let changed = if first.swap(false, Ordering::Relaxed) {
                Some((Some(Stamp::Retry), user::UserKeys::default()))
            } else {
                read(path, last)
            };
            (true, changed)
        });
    });
    assert!(shell.read_with(cx, |shell, _| shell.user_keys.stamp == Some(Stamp::Retry)));
    cx.executor().advance_clock(FALLBACK_POLL);
    await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            shell.user_keys.facts.keys.bindings == user::parse(FIRST).bindings
        })
    });
}

#[gpui::test]
fn mounted_keys_on_a_blind_watch_poll_for_unreported_changes(cx: &mut gpui::TestAppContext) {
    use super::super::super::user_keys_tests::{await_keys, mount_with};

    let fixture = scratch("user-keys-blind");
    let dir = fixture.path().join("watched");
    fs::create_dir(&dir).unwrap();
    let watched = dir.join("keys.toml");
    let external = fixture.path().join("remote-keys.toml");
    fs::write(&watched, FIRST).unwrap();
    fs::write(&external, FIRST).unwrap();
    let (watcher, events) = watch(&watched);
    let _watcher = watcher.expect("kernel watch arms on the simulated blind mount");
    let outside = external.clone();
    let (shell, cx) = mount_with(cx, watched, |shell, window, cx| {
        shell.follow_user_keys_with(window, cx, move |_, last| (false, read(&outside, last)));
    });
    let matches =
        |shell: &Shell, text| shell.user_keys.facts.keys.bindings == user::parse(text).bindings;
    assert!(shell.read_with(cx, |shell, _| matches(shell, FIRST)));

    fs::write(&external, SECOND).unwrap();
    assert_eq!(
        signal(&events, QUIET),
        None,
        "external edit delivered no inotify event"
    );
    cx.executor().advance_clock(FALLBACK_POLL);
    await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| matches(shell, SECOND))
    });
}

#[gpui::test]
fn user_keys_existing_idle_host_bootstraps_after_file_load(cx: &mut gpui::TestAppContext) {
    let root = scratch("deferred-key-host");
    let file = root.path().join("keys.toml");
    std::fs::write(
        &file,
        "[[ctrlshift]]\nkey = \"K\"\naction = \"example.checksums:sha256\"\n",
    )
    .unwrap();
    use super::super::super::user_keys_tests::checksums;
    use super::super::{test_fixture, Bound};
    use crate::backend::Backend;
    use flea::keys::user::Verdict;
    use flea::ui_logic_settings_pages::pages::user_key_rows;
    let host = cx.update(crate::g2::plugins::service);
    host.update(cx, |host, _| host.plugins = vec![checksums()]);
    cx.executor().allow_parking();
    // Hold the first Shell frame while the real read and deferred attachment run.
    let cx = cx.add_empty_window();
    let (backend, _requests) = Backend::test_channel();
    let shell = gpui::AppContext::new(cx, |cx| crate::state::tests::shell_with(backend, cx));
    shell.update_in(cx, |shell, window, cx| {
        shell.launch.settings.data = flea::uistate::from_file("{}");
        shell.user_keys.path = Some(file);
        test_fixture::seed(shell, cx);
        shell.follow_user_keys(window, cx);
        shell.start_plugins(window, cx);
    });
    cx.run_until_parked();
    shell.update_in(cx, |shell, _, _| {
        assert!(
            shell.plugins.host.is_none(),
            "key file loads before attachment"
        );
        assert_eq!(shell.user_keys.facts.keys.bindings.len(), 1);
        assert!(!shell.user_keys.facts.declares("example.checksums:sha256"));
    });
    cx.executor().advance_clock(Duration::from_millis(2));
    cx.run_until_parked();
    shell.update(cx, |shell, _| {
        assert!(
            shell.plugins.host.is_some(),
            "deferred attachment completed"
        );
        assert!(
            shell.user_keys.facts.declares("example.checksums:sha256"),
            "attaching an idle existing host must initialize the key facts"
        );
        assert_eq!(
            shell.user_keys.facts.current_verdicts("default").unwrap(),
            &[Verdict::Live]
        );
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("ctrl-shift-k").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        assert_eq!(
            shell.user_key("default", &event, gpui::Modifiers::none()),
            Some(Bound::Plugin("example.checksums:sha256".into()))
        );
        let rows = user_key_rows(&shell.user_keys.facts, "default");
        assert_eq!(rows[1].items.len(), 1, "Settings shares the live verdict");
    });
}
