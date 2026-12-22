//! Which early listings a pane adopts, and how the others are let go.
use super::*;
use crate::window::startup::{Arguments, Settings};
use std::{
    io::{Read, Write},
    os::unix::{net::UnixStream, process::CommandExt},
    process::Command,
    sync::mpsc,
    time::Duration,
};

const LONG: Duration = Duration::from_secs(5);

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
        select: None,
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
        select: None,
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
            first: 350,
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
