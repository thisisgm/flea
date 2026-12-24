//! Checks idle sleep, watch re-arming, timed fallback, and shutdown.
use super::{start, start_with, DirWatch};
use std::{sync::mpsc, time::Duration};

// A tick no test run reaches, so only an inotify event can wake.
const UNREACHED_TICK: Duration = Duration::from_secs(3600);
const GUARD: Duration = Duration::from_secs(10);
// Long enough for a stray tick or event to land if one were coming.
const QUIET: Duration = Duration::from_millis(300);

#[path = "dirwake/test_fixture.rs"]
mod fixture;
pub(crate) use fixture::{scratch, Scratch};

#[test]
fn a_watched_folder_sleeps_until_a_file_in_it_changes() {
    let fixture = scratch("sleeps");
    let dir = fixture.path().to_path_buf();
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![dir.clone().into()],
        Duration::from_millis(10),
        move || send.send(()).is_ok(),
    )
    .unwrap();
    // A 10 ms tick would have fired many times by now if a fully watched folder still ticked.
    assert!(
        woken.recv_timeout(QUIET).is_err(),
        "a fully watched folder must not tick"
    );
    std::fs::write(dir.join("ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "a write in the folder must wake"
    );
}

#[test]
fn a_folder_created_later_is_seen_through_its_parent_and_then_watched() {
    let fixture = scratch("later");
    let root = fixture.path().to_path_buf();
    let dir = root.join("state/flea");
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![dir.clone().into()],
        Duration::from_millis(10),
        move || send.send(()).is_ok(),
    )
    .unwrap();
    assert!(matches!(
        woken.recv_timeout(QUIET),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "creating the folder must wake"
    );
    // Each level of the new path may wake once; drain those before the write that matters.
    while woken.recv_timeout(QUIET).is_ok() {}
    std::fs::write(dir.join("ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "a write in the new folder must wake once it is armed"
    );
}

#[test]
fn dropping_the_handle_ends_the_thread() {
    let fixture = scratch("drop");
    let dir = fixture.path().to_path_buf();
    let (send, woken) = mpsc::channel::<()>();
    let wake = start(
        "test",
        vec![dir.clone().into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    drop(wake);
    // The thread owned the only sender; it ends, so the channel disconnects instead of timing out.
    assert!(matches!(
        woken.recv_timeout(GUARD),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

// Every wake already sent is taken first; the thread then ends, so the channel disconnects.
fn ends(woken: &mpsc::Receiver<()>) -> bool {
    loop {
        match woken.recv_timeout(GUARD) {
            Ok(()) => {}
            Err(error) => return error == mpsc::RecvTimeoutError::Disconnected,
        }
    }
}

#[test]
fn ancestor_watches_ignore_unrelated_children_after_a_missing_folder_appears() {
    let fixture = scratch("unwatch");
    let root = fixture.path().to_path_buf();
    let dir = root.join("state/flea");
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![dir.clone().into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "creating the folder must wake"
    );
    while woken.recv_timeout(QUIET).is_ok() {}
    // Each ancestor should report only events for the next component of the watched path.
    std::fs::write(root.join("other-app.state"), "x").unwrap();
    std::fs::create_dir(root.join("state/other")).unwrap();
    assert!(
        woken.recv_timeout(QUIET).is_err(),
        "unrelated ancestor entries must not wake"
    );
    std::fs::write(dir.join("ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "the folder itself must still wake"
    );
}

#[test]
fn a_repointed_folder_link_follows_its_new_target() {
    let fixture = scratch("relink");
    let root = fixture.path().to_path_buf();
    for target in ["a", "b"] {
        std::fs::create_dir(root.join(target)).unwrap();
    }
    let link = root.join("flea");
    std::os::unix::fs::symlink("a", &link).unwrap();
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![link.clone().into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    // Replaced the way a dotfile manager does it: a new link renamed over the old one.
    std::os::unix::fs::symlink("b", root.join("flea.new")).unwrap();
    std::fs::rename(root.join("flea.new"), &link).unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "repointing the link must wake"
    );
    while woken.recv_timeout(QUIET).is_ok() {}
    std::fs::write(root.join("b/ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "a write in the new target must wake"
    );
    while woken.recv_timeout(QUIET).is_ok() {}
    std::fs::write(root.join("a/ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(QUIET).is_err(),
        "the old target must no longer wake"
    );
}

#[test]
fn replacing_a_plain_parent_rearms_the_watched_folder() {
    let fixture = scratch("ancestor-rename");
    let parent = fixture.path().join("state");
    let dir = parent.join("flea");
    std::fs::create_dir_all(&dir).unwrap();
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![dir.clone().into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();

    std::fs::rename(&parent, parent.with_extension("old")).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ui.json"), "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "replacing a plain parent must wake before the fallback tick"
    );
    while woken.recv_timeout(QUIET).is_ok() {}
    std::fs::write(dir.join("ui.json"), "{\"changed\":true}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "writes in the replacement folder must wake after it is armed"
    );
}

const TICK: Duration = Duration::from_millis(20);

fn ticks(woken: &mpsc::Receiver<()>) -> bool {
    (0..3).all(|_| woken.recv_timeout(GUARD).is_ok())
}

#[test]
fn a_folder_inotify_refuses_falls_back_to_the_tick_and_a_drop_still_ends_it() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = scratch("refused");
    let dir = fixture.path().to_path_buf();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads any folder, so the watch would succeed and there is nothing to refuse.
    let proof = std::fs::read_dir(&dir).is_err().then(|| {
        let (send, woken) = mpsc::channel();
        let wake = start("test", vec![dir.clone().into()], TICK, move || {
            send.send(()).is_ok()
        });
        let ticked = wake.is_ok() && ticks(&woken);
        drop(wake);
        (ticked, ends(&woken))
    });
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    if let Some((ticked, stopped)) = proof {
        assert!(ticked, "a refused watch must keep the tick");
        assert!(stopped, "dropping the handle must end a ticking thread");
    }
}

#[test]
fn a_refused_ancestor_watch_keeps_the_tick_for_an_accessible_child() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = scratch("refused-ancestor");
    let parent = fixture.path().join("state");
    let child = parent.join("flea");
    std::fs::create_dir_all(&child).unwrap();
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o300)).unwrap();
    let proof = std::fs::read_dir(&parent).is_err().then(|| {
        let accessible = std::fs::read_dir(&child).is_ok();
        let (send, woken) = mpsc::channel();
        let wake = start("test", vec![child.into()], TICK, move || {
            send.send(()).is_ok()
        });
        (accessible, wake.is_ok() && ticks(&woken))
    });
    std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o700)).unwrap();
    if let Some((accessible, ticked)) = proof {
        assert!(accessible, "the child must still be readable");
        assert!(ticked, "the refused ancestor watch must keep the tick");
    }
}

#[test]
fn without_inotify_the_tick_still_wakes_and_a_drop_still_ends_it() {
    let fixture = scratch("noinotify");
    let dir = fixture.path().to_path_buf();
    let (send, woken) = mpsc::channel();
    let wake = start_with(
        "test",
        vec![dir.clone().into()],
        TICK,
        move || send.send(()).is_ok(),
        false,
        || {},
    )
    .unwrap();
    assert!(ticks(&woken), "without inotify the tick must still wake");
    drop(wake);
    assert!(
        ends(&woken),
        "dropping the handle must end a ticking thread"
    );
}

#[test]
fn a_change_queued_during_rearm_is_not_drained_unseen() {
    let fixture = scratch("mid-arm");
    let dir = fixture.path().to_path_buf();
    let (send, woken) = mpsc::channel();
    let during_arm = dir.join("during-arm");
    let mut once = true;
    let _wake = start_with(
        "test",
        vec![dir.clone().into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
        true,
        move || {
            if std::mem::take(&mut once) {
                std::fs::create_dir(&during_arm).unwrap();
            }
        },
    )
    .unwrap();
    std::fs::create_dir(dir.join("initial-event")).unwrap();
    assert!(woken.recv_timeout(GUARD).is_ok());
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "mid-arm event must wake again"
    );
    assert!(woken.recv_timeout(QUIET).is_err());
}

#[test]
fn an_ignored_only_batch_does_not_wake() {
    let mut event = [0; super::EVENT_HEADER];
    event[..4].copy_from_slice(&1i32.to_ne_bytes());
    event[4..8].copy_from_slice(&super::IN_IGNORED.to_ne_bytes());
    let watches = super::Watches::from([(1, vec![None])]);
    assert!(!super::matches_events(&event, &watches));
    event[4..8].copy_from_slice(&super::IN_DELETE_SELF.to_ne_bytes());
    assert!(super::matches_events(&event, &watches));
}

#[test]
fn writing_through_a_separate_file_link_target_wakes_the_worker() {
    let fixture = scratch("file-link");
    let dir = fixture.path();
    let link = dir.join("config/ui.json");
    let target = dir.join("dotfiles/ui.json");
    std::fs::create_dir(dir.join("config")).unwrap();
    std::fs::create_dir(dir.join("dotfiles")).unwrap();
    std::os::unix::fs::symlink("../dotfiles/ui.json", &link).unwrap();
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![DirWatch::file(&link).unwrap()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    std::fs::write(target, "{}").unwrap();
    assert!(
        woken.recv_timeout(GUARD).is_ok(),
        "creating the target must wake"
    );
}

#[test]
fn writing_through_a_hard_link_in_an_unwatched_folder_wakes_the_worker() {
    for link_exists_at_start in [true, false] {
        let fixture = scratch("hard-link");
        let watched = fixture.path().join("watched");
        let unwatched = fixture.path().join("unwatched");
        std::fs::create_dir(&watched).unwrap();
        std::fs::create_dir(&unwatched).unwrap();
        let file = watched.join("ui.json");
        let alias = unwatched.join("alias.json");
        std::fs::write(&file, "{}").unwrap();
        if link_exists_at_start {
            std::fs::hard_link(&file, &alias).unwrap();
        }
        let (send, woken) = mpsc::channel();
        let wake = start(
            "test",
            vec![DirWatch::file(&file).unwrap()],
            UNREACHED_TICK,
            move || send.send(()).is_ok(),
        )
        .unwrap();
        if !link_exists_at_start {
            std::fs::hard_link(&file, &alias).unwrap();
            // Drain the link count change before checking the write.
            while woken.recv_timeout(QUIET).is_ok() {}
        }
        std::fs::write(&alias, r#"{"changed":true}"#).unwrap();
        assert!(
            woken.recv_timeout(GUARD).is_ok(),
            "the hard-link write must wake without the fallback poll"
        );
        drop(wake);
        assert!(ends(&woken));
    }
}

#[test]
fn replacing_a_symlink_above_a_watched_folder_rearms_the_folder() {
    let fixture = scratch("ancestor-link");
    let dir = fixture.path();
    for target in ["local", "moved"] {
        std::fs::create_dir_all(dir.join(target).join("flea")).unwrap();
    }
    let link = dir.join("state");
    std::os::unix::fs::symlink("local", &link).unwrap();
    let (send, woken) = mpsc::channel();
    let _wake = start(
        "test",
        vec![link.join("flea").into()],
        UNREACHED_TICK,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    let replacement = dir.join("new");
    std::os::unix::fs::symlink("moved", &replacement).unwrap();
    std::fs::rename(replacement, link).unwrap();
    assert!(woken.recv_timeout(GUARD).is_ok());
    while woken.recv_timeout(QUIET).is_ok() {}
    std::fs::write(dir.join("moved/flea/ui.json"), "{}").unwrap();
    assert!(woken.recv_timeout(GUARD).is_ok());
}
