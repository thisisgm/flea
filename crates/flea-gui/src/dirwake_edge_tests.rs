use super::{start, start_loop, start_observed, tests::scratch, DirWatch, MountEvents};
use std::{
    fs,
    os::fd::AsRawFd,
    os::unix::{fs::PermissionsExt, net::UnixDatagram},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, RecvTimeoutError},
        Arc,
    },
    time::{Duration, Instant},
};

const GUARD: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(150);
const EVENT_ONLY: Duration = Duration::from_secs(3600);

#[test]
fn a_directory_that_is_also_an_ancestor_keeps_its_write_mask() {
    let fixture = scratch("mask-add");
    let a = fixture.path().join("a");
    let b = a.join("b");
    fs::create_dir_all(&b).unwrap();
    let file = a.join("existing");
    fs::write(&file, "before").unwrap();
    let (send, wakes) = channel();
    let _watch = start("test", vec![a.into(), b.into()], EVENT_ONLY, move || {
        send.send(()).is_ok()
    })
    .unwrap();
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    fs::write(&file, "after").unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("in-place write wakes the target watch");
}

#[test]
fn a_file_in_place_of_an_ancestor_parks_then_recovers() {
    let fixture = scratch("not-a-directory");
    let blocked = fixture.path().join("blocked");
    fs::write(&blocked, "not a directory").unwrap();
    let path = blocked.join("sub/file");
    let (send, wakes) = channel();
    let _watch = start(
        "test",
        vec![DirWatch::file(&path).unwrap()],
        Duration::from_millis(10),
        move || send.send(()).is_ok(),
    )
    .unwrap();
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    fs::rename(&blocked, fixture.path().join("previous")).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("replacing the blocked component wakes");
    while wakes.recv_timeout(QUIET).is_ok() {}
    fs::write(&path, "now reachable").unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("the recovered directory watches the target");
}

#[test]
fn ancestor_sibling_writes_do_not_even_drain_inotify() {
    let fixture = scratch("ancestor-narrow");
    let target = fixture.path().join("target");
    fs::create_dir(&target).unwrap();
    let sibling = fixture.path().join("ancestor-narrow-sibling");
    fs::write(&sibling, "before").unwrap();
    let (send, drains) = channel();
    let _watch = start_observed(
        "test",
        vec![target.clone().into()],
        EVENT_ONLY,
        || true,
        true,
        || {},
        move |batch| {
            if super::events(batch).any(|(_, _, name)| {
                matches!(name, b"ancestor-narrow-sibling" | b"ancestor-narrow-inside")
            }) {
                let _ = send.send(());
            }
        },
    )
    .unwrap();
    fs::write(&sibling, "after").unwrap();
    fs::set_permissions(&sibling, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(drains.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    fs::write(target.join("ancestor-narrow-inside"), "event").unwrap();
    drains
        .recv_timeout(GUARD)
        .expect("a target write reaches the drain hook");
}

#[test]
fn chmod_through_the_watched_name_wakes_without_a_tick() {
    let fixture = scratch("chmod-direct");
    let path = fixture.path().join("file");
    fs::write(&path, "keys").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&path).is_ok() {
        eprintln!("skipping parent-only chmod: this user can watch a mode-000 inode");
        return;
    }
    let (send, wakes) = channel();
    let _watch = start(
        "test",
        vec![DirWatch::file(&path).unwrap()],
        EVENT_ONLY,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("parent coverage sees chmod on the watched name");
}

#[test]
fn chmod_through_an_unwatched_link_recovers_incomplete_inode_coverage() {
    let fixture = scratch("chmod-hardlink");
    let watched = fixture.path().join("watched");
    let outside = fixture.path().join("outside");
    fs::create_dir(&watched).unwrap();
    fs::create_dir(&outside).unwrap();
    let path = watched.join("file");
    let link = outside.join("link");
    fs::write(&path, "keys").unwrap();
    fs::hard_link(&path, &link).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let eacces = fs::File::open(&path).is_err();
    let (send, wakes) = channel();
    let _watch = start(
        "test",
        vec![DirWatch::file(&path).unwrap()],
        Duration::from_millis(30),
        move || send.send(()).is_ok(),
    )
    .unwrap();
    if eacces {
        wakes
            .recv_timeout(GUARD)
            .expect("unavailable inode coverage starts retries");
    }
    fs::set_permissions(&link, fs::Permissions::from_mode(0o600)).unwrap();
    let deadline = std::time::Instant::now() + GUARD;
    while wakes.recv_timeout(QUIET).is_ok() {
        assert!(
            std::time::Instant::now() < deadline,
            "inode watch kept retrying"
        );
    }
    fs::write(&link, "new bindings").unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("re-armed inode sees writes through the other name");
}

#[test]
fn mount_signal_rearms_the_path_without_an_inotify_event() {
    let fixture = scratch("mount-rearm");
    let path = fixture.path().join("file");
    fs::write(&path, "keys").unwrap();
    let (notify, mount_fd) = UnixDatagram::pair().unwrap();
    let (send, wakes) = channel();
    let (rearm, rearmed) = channel();
    let _watch = start_loop(
        "test",
        vec![DirWatch::file(&path).unwrap()],
        EVENT_ONLY,
        move |_| send.send(()).is_ok(),
        true,
        (
            move || {
                let _ = rearm.send(());
            },
            |_| {},
        ),
        MountEvents::Simulated(mount_fd),
    )
    .unwrap();

    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    notify.send(b"mount").unwrap();
    wakes
        .recv_timeout(GUARD)
        .expect("mount change wakes the reader");
    assert_eq!(
        rearmed.try_recv(),
        Ok(()),
        "re-arm runs before the reader wakes"
    );
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
}

fn mount_subscription_when(mut available: impl FnMut() -> bool + Send + 'static) -> MountEvents {
    let socket = UnixDatagram::unbound().unwrap();
    let mut opened = false;
    MountEvents::Scripted(Box::new(move || {
        if available() {
            (socket.as_raw_fd(), !std::mem::replace(&mut opened, true))
        } else {
            (-1, false)
        }
    }))
}

#[test]
fn unavailable_mount_subscription_ticks_until_it_returns() {
    let fixture = scratch("mount-fallback");
    let tick = Duration::from_millis(25);
    let (send, wakes) = channel();
    let available = Arc::new(AtomicBool::new(false));
    let ready = Arc::clone(&available);
    let mut ticks = 0;
    let started = Instant::now();
    let _watch = start_loop(
        "test",
        vec![fixture.path().to_path_buf().into()],
        tick,
        move |_| {
            ticks += 1;
            if ticks == 2 {
                available.store(true, Ordering::Relaxed);
            }
            send.send(Instant::now()).is_ok()
        },
        true,
        (|| {}, |_| {}),
        mount_subscription_when(move || ready.load(Ordering::Relaxed)),
    )
    .unwrap();

    let first = wakes
        .recv_timeout(GUARD)
        .expect("mount fallback first tick");
    let second = wakes
        .recv_timeout(GUARD)
        .expect("mount fallback second tick");
    assert!(first.duration_since(started) >= tick);
    assert!(second.duration_since(first) >= tick);
    wakes.recv_timeout(GUARD).expect("mount subscription wake");
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
}

#[test]
fn a_poll_without_a_watch_slows_down_until_the_worker_finds_a_change() {
    let fixture = scratch("backoff");
    let tick = Duration::from_millis(400);
    let (send, wakes) = channel();
    let watch = start_loop(
        "test",
        vec![fixture.path().to_path_buf().into()],
        tick,
        move |_| send.send(Instant::now()).is_ok(),
        false,
        (|| {}, |_| {}),
        MountEvents::Off,
    )
    .unwrap();
    let first = wakes.recv_timeout(GUARD).expect("the first poll");
    assert_eq!(
        wakes.recv_timeout(tick * 3),
        Err(RecvTimeoutError::Timeout),
        "a quiet poll waits longer the second time"
    );
    watch.found_change();
    let reset = wakes.recv_timeout(GUARD).expect("the poll after a change");
    assert!(
        reset.duration_since(first) < Duration::from_secs(2),
        "a change brings the short wait back"
    );
    drop(watch);
    assert_eq!(
        wakes.recv_timeout(GUARD),
        Err(RecvTimeoutError::Disconnected),
        "the drop still ends the thread"
    );
}

#[test]
fn reopened_mount_subscription_rearms_and_wakes_without_a_tick() {
    let fixture = scratch("mount-reopen");
    let (send, wakes) = channel();
    let (rearm, rearmed) = channel();
    let mut probed = false;
    let _watch = start_loop(
        "test",
        vec![fixture.path().to_path_buf().into()],
        EVENT_ONLY,
        move |_| send.send(()).is_ok(),
        true,
        (
            move || {
                let _ = rearm.send(());
            },
            |_| {},
        ),
        mount_subscription_when(move || std::mem::replace(&mut probed, true)),
    )
    .unwrap();

    wakes
        .recv_timeout(GUARD)
        .expect("reopened mount subscription wakes");
    assert_eq!(rearmed.try_recv(), Ok(()), "re-arm precedes the wake");
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
}

static STOP_RACE_GATE: std::sync::Mutex<
    Option<(std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>)>,
> = std::sync::Mutex::new(None);

pub(super) fn pause_before_signal_drain(name: &str) {
    if name != "stop-race" {
        return;
    }
    let gate = STOP_RACE_GATE.lock().unwrap().take();
    if let Some((entered, release)) = gate {
        let _ = entered.send(());
        let _ = release.recv_timeout(GUARD);
    }
}

#[test]
fn drop_during_found_change_wake_still_ends_the_thread() {
    let fixture = scratch("stop-race");
    let (entered_tx, entered_rx) = channel();
    let (release_tx, release_rx) = channel();
    *STOP_RACE_GATE.lock().unwrap() = Some((entered_tx, release_rx));
    let (send, wakes) = channel::<()>();
    let watch = start_loop(
        "stop-race",
        vec![fixture.path().to_path_buf().into()],
        EVENT_ONLY,
        move |_| send.send(()).is_ok(),
        true,
        (|| {}, |_| {}),
        MountEvents::Off,
    )
    .unwrap();
    watch.found_change();
    entered_rx
        .recv_timeout(GUARD)
        .expect("worker reached signal drain after found_change");
    drop(watch);
    let _ = release_tx.send(());
    assert_eq!(
        wakes.recv_timeout(GUARD),
        Err(RecvTimeoutError::Disconnected),
        "drop racing with found_change must still end the thread"
    );
}

#[test]
fn truncating_write_waits_for_close_write_before_waking() {
    use std::io::Write;
    let fixture = scratch("trunc-close");
    let file = fixture.path().join("language");
    fs::write(&file, "en\n").unwrap();
    let (send, wakes) = channel();
    let _watch = start(
        "trunc-close",
        vec![DirWatch::file(&file).unwrap()],
        EVENT_ONLY,
        move || send.send(()).is_ok(),
    )
    .unwrap();
    let mut handle = fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&file)
        .unwrap();
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    handle.write_all(b"ur\n").unwrap();
    assert_eq!(wakes.recv_timeout(QUIET), Err(RecvTimeoutError::Timeout));
    drop(handle);
    wakes.recv_timeout(GUARD).expect("close_write wakes reader");
    assert_eq!(fs::read_to_string(&file).unwrap(), "ur\n");
}
