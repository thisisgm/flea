//! Which early listings a pane adopts, and how the others are let go.
use super::*;
use crate::window::startup::{Arguments, Settings};
use std::{
    io::{Read, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};

const LONG: Duration = Duration::from_secs(5);

#[test]
fn early_and_mounted_launch_lists_share_the_panes_request_number() {
    use crate::{
        tabs::host::Host,
        window::{locale::Snapshot, pane::PaneHost},
    };
    use std::sync::Arc;

    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let mut failures = Vec::new();
    for view in ["list", "grid", "columns"] {
        let settings = flea::jsondoc::parse(&format!(r#"{{"view":"{view}"}}"#)).unwrap();
        let launch = Launch::resolve(
            Settings::from_json(settings),
            Arguments::default(),
            "/files",
        );
        let tear_off = transfer::Launch::default();
        let [Some(early), None] = StartupWork::listings(&launch, &tear_off) else {
            panic!("{view} starts one early list");
        };
        let path = &launch.paths[0];
        let mut tabs = Host::new(&launch.settings, path);
        tabs.launch = tear_off;
        let mut host = PaneHost::new(path.clone(), launch.select[0].clone(), 600., &locale);
        *host.nav.folders.borrow_mut() =
            Folders::from_settings(&launch.settings.data, launch.settings.newest.clone());
        let mut mounted = tabs.start_listing(&mut host, 0, 0);
        let expected = Some(host.pane.list_requests);
        let requests = (early.request, mounted.request);
        let starting = StartingPane {
            listing: early,
            backend: Some(Err(io::Error::other("fixture"))),
        };
        let adopted = starting.adopt(&mut mounted).is_some();
        if requests != (expected, expected) || !adopted {
            failures.push(format!(
                "{view}: requests {requests:?}, expected {expected:?}, adopted {adopted}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn listing(path: &str) -> Listing {
    Listing {
        path: path.into(),
        first: 340,
        hidden: false,
        want_changed: false,
        order: Default::default(),
        folders_first: false,
        group_by_kind: false,
        hidden_last: false,
        folder_size: Default::default(),
        select: None,
        request: None,
    }
}

#[test]
fn adoption_uses_the_sent_row_count_and_checks_all_listing_inputs() {
    let launch = Launch::resolve(
        Settings::from_json(flea::jsondoc::Json::Null),
        Arguments::default(),
        "/files",
    );
    let folders = Folders::from_settings(&launch.settings.data, Vec::new());
    let listed = Listing {
        path: launch.paths[0].clone(),
        first: 340,
        hidden: false,
        want_changed: false,
        order: folders.order_for(&launch.paths[0]),
        folders_first: false,
        group_by_kind: false,
        hidden_last: false,
        folder_size: Default::default(),
        select: None,
        request: None,
    };
    let starting = || StartingPane {
        listing: listed.clone(),
        backend: Some(Err(io::Error::other("fixture"))),
    };
    let mut requested = Listing {
        first: 320,
        ..listed.clone()
    };
    assert!(starting().adopt(&mut requested).is_some());
    assert_eq!(requested.first, 340);
    for mut mismatch in [
        Listing {
            hidden: true,
            ..listed.clone()
        },
        Listing {
            path: "/elsewhere".into(),
            ..listed.clone()
        },
        Listing {
            select: Some("/files/name".into()),
            ..listed.clone()
        },
        Listing {
            first: 341 + 2 * crate::pane::requests::BUFFER,
            ..listed.clone()
        },
    ] {
        let first = mismatch.first;
        assert!(starting().adopt(&mut mismatch).is_none());
        assert_eq!(mismatch.first, first);
    }
}

#[test]
fn a_rejected_listing_never_holds_the_window_while_its_worker_starts_and_reaps() {
    let (mut gate, held) = UnixStream::pair().unwrap();
    let (mut reached, entered) = UnixStream::pair().unwrap();
    reached.set_read_timeout(Some(LONG)).unwrap();
    let mut command = Command::new("sleep");
    command.arg("600");
    // SAFETY: the hook only reads and writes its own sockets between fork and exec, which is async-signal-safe.
    unsafe {
        command.pre_exec(move || {
            (&entered).write_all(&[1])?;
            (&held).read_exact(&mut [0])
        });
    }
    let backend = Backend::start_with(command, r#"{"c":"noop"}"#.into()).unwrap();
    // spawn returns only once the child execs, so the worker is held there until the gate opens.
    reached.read_exact(&mut [0]).unwrap();
    let drained = backend.drained();
    let starting = StartingPane {
        listing: listing("/files"),
        backend: Some(Ok(backend)),
    };
    let (done, window) = mpsc::channel();
    let foreground = std::thread::spawn(move || {
        let mut asked = Listing {
            select: Some("/files/name".into()),
            ..listing("/files")
        };
        let _ = done.send(starting.adopt(&mut asked).is_none());
    });
    let continued = window.recv_timeout(LONG);
    let pending = drained.try_recv().is_err();
    gate.write_all(&[1]).unwrap();
    foreground.join().unwrap();
    assert_eq!(
        continued,
        Ok(true),
        "the window waited for a listing it had refused"
    );
    assert!(pending, "the worker finished before its gate opened");
    let until = Instant::now() + LONG;
    while drained.try_recv().is_err() {
        assert!(
            Instant::now() < until,
            "the worker never killed and reaped the refused child"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_tear_off_with_a_cursor_or_order_starts_no_listing_for_its_own_pane() {
    let launch = |settings: &str, path: Option<&str>| {
        Launch::resolve(
            Settings::from_json(flea::jsondoc::parse(settings).unwrap()),
            Arguments {
                path: path.map(Into::into),
                select: None,
            },
            "/files",
        )
    };
    let started = |launch: &Launch, tear_off: &transfer::Launch| {
        StartupWork::listings(launch, tear_off).map(|listing| listing.map(|listing| listing.path))
    };
    let plain = transfer::Launch::default();
    let cursor = transfer::Launch {
        cursor: "note.txt".into(),
        ..Default::default()
    };
    let sorted = transfer::Launch {
        sort: Some(crate::navigation::sort::Snapshot {
            path: "/files".into(),
            order: Default::default(),
        }),
        ..Default::default()
    };
    let single = launch("{}", None);
    assert_eq!(started(&single, &plain), [Some("/files".into()), None]);
    let dual = launch(
        r#"{"view":"dual","dual":{"paths":["/left","/right"],"focus":1}}"#,
        None,
    );
    assert_eq!(
        started(&dual, &plain),
        [Some("/left".into()), Some("/right".into())]
    );
    for carried in [cursor, sorted] {
        assert_eq!(started(&single, &carried), [None, None]);
        assert_eq!(started(&dual, &carried), [Some("/left".into()), None]);
    }
}

#[test]
fn row_views_first_list_a_short_window_that_still_fills_a_tall_one() {
    let first = |view: &str| {
        let settings = flea::jsondoc::parse(&format!(r#"{{"view":"{view}"}}"#)).unwrap();
        let launch = Launch::resolve(
            Settings::from_json(settings),
            Arguments::default(),
            "/files",
        );
        let [listing, _] = StartupWork::listings(&launch, &transfer::Launch::default());
        listing.unwrap().first
    };
    for view in ["columns", "list", "dual"] {
        assert_eq!(first(view), FIRST_LIST_ROWS, "{view}");
    }
    assert!(
        first("grid") > FIRST_LIST_ROWS,
        "a Grid fills several tiles a row"
    );
    // Three default windows of the shortest estimated row, so the first frame and a page of scrolling have rows.
    assert!(FIRST_LIST_ROWS as f32 * ESTIMATED_ROW_HEIGHT >= 3. * WINDOW_HEIGHT);
}

#[gpui::test]
fn a_stalled_rail_seed_probe_never_blocks_window_construction(cx: &mut gpui::TestAppContext) {
    use crate::g2::device_rail::process::{Event, Handle, Outcome};
    use crate::{state::Shell, window::locale::Snapshot};
    use std::sync::Arc;

    let (ready_handle, ready_events, _) = Handle::probed();
    let ready_probe = seed::ReadyProbe::from_handle(ready_handle, LONG);
    let ready_done = ready_probe.drained();
    ready_events
        .send_blocking(Event::Exited(Outcome {
            code: 0,
            stdout: r#"{"blockdevices":[]}"#.into(),
            stderr: String::new(),
        }))
        .unwrap();
    drop(ready_events);
    let until = Instant::now() + LONG;
    while matches!(
        ready_done.try_recv(),
        Err(async_channel::TryRecvError::Empty)
    ) {
        assert!(Instant::now() < until, "ready rail seed did not complete");
        std::thread::sleep(Duration::from_millis(2));
    }
    let mut ready_work = StartupWork {
        panes: [None, None],
        devices: Some(ready_probe),
        network: None,
    };
    ready_work.mount_rail_seed();
    assert_eq!(
        seed::take().map(|s| s.listing).as_deref(),
        Some(r#"{"blockdevices":[]}"#)
    );

    let (handle, held_events, kill_probe) = Handle::probed();
    let stalled = seed::ReadyProbe::from_handle(handle, Duration::from_secs(60));
    let drained = stalled.drained();
    let work = StartupWork {
        panes: [None, None],
        devices: Some(stalled),
        network: None,
    };
    let launch = Launch::resolve(
        Settings::from_json(flea::jsondoc::Json::Null),
        Arguments {
            path: Some("/files".into()),
            select: None,
        },
        "/files",
    );
    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let (_ipc_tx, ipc_rx) = async_channel::bounded(1);
    cx.scheduler().allow_parking();
    Backend::test_scope(cx);
    let _window =
        cx.add_window(|window, cx| Shell::new_with_work(launch, work, locale, ipc_rx, window, cx));
    assert!(
        matches!(drained.try_recv(), Err(async_channel::TryRecvError::Empty)),
        "window construction waited for a stalled rail seed probe"
    );
    // The rail's own listing answers first, which is what lets a probe that outlived the mount go.
    cx.run_until_parked();
    let until = Instant::now() + LONG;
    while !kill_probe.killed() {
        assert!(Instant::now() < until, "stalled probe was never killed");
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(held_events);
    let until = Instant::now() + LONG;
    while matches!(drained.try_recv(), Err(async_channel::TryRecvError::Empty)) {
        assert!(Instant::now() < until, "stalled probe never reaped");
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}
