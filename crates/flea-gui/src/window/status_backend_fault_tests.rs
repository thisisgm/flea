use super::*;

#[path = "status_backend_garbled_tests.rs"]
mod garbled;
#[path = "status_backend_recent_tests.rs"]
mod recent;

// EY-468: one line the backend writes that is not protocol costs that line only; the listing stays, as v0.3.12 does.
#[gpui::test]
fn ey468_one_garbled_backend_line_keeps_the_listing_and_selection(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    frame(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.cursor = 3;
            *host.selected = vec![3];
        })
        .unwrap();
    assert_eq!(read(cx, handle, "state"), Reply::value("ready"));
    let before = handle
        .update(cx, |shell, _, _| {
            shell.panes[0].as_ref().unwrap().error.clone()
        })
        .unwrap();
    handle
        .update(cx, |shell, window, cx| {
            let garbled = Backend::test_wire_line("harness: this line is not backend protocol");
            shell.receive(0, garbled, window, cx);
        })
        .unwrap();
    frame(cx, handle);
    assert_eq!(read(cx, handle, "state"), Reply::value("ready"));
    assert_eq!(
        read(cx, handle, "lastMessage"),
        Reply::value("That action could not be completed; try again.")
    );
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.held.total, 1000);
            assert_eq!(host.pane.cursor, 3);
            assert_eq!(host.selected, vec![3]);
            assert_eq!(host.error, before, "the pane's own error is not replaced");
        })
        .unwrap();
}

// EY-468 garble@list: the line lands while the list is out; v0.3.12 still lands the pair that follows it.
#[gpui::test]
fn ey468_a_garbled_line_after_the_list_request_keeps_the_listing(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            assert!(pane.begin("/next".into(), Default::default(), pane.now()));
            shell.receive(0, Backend::test_wire_line("garbled"), window, cx);
            assert!(
                shell.panes[0].as_ref().unwrap().pane.busy(),
                "the list stays out"
            );
        })
        .unwrap();
    garbled::advance(cx, 500);
    handle
        .update(cx, |shell, window, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.pane.busy());
            assert!(!shell.surfaces[0].garbled_swap());
            garbled::pair(shell, "/next", 10, 10, window, cx);
        })
        .unwrap();
    for _ in 0..4 {
        frame(cx, handle);
    }
    assert_eq!(read(cx, handle, "state"), Reply::value("ready"));
    assert_eq!(
        read(cx, handle, "lastMessage"),
        Reply::value("That action could not be completed; try again.")
    );
    handle
        .update(cx, |shell, _, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert_eq!((pane.path(), pane.held.total), ("/next", 10));
        })
        .unwrap();
}

#[test]
fn ey468_garbled_diagnostics_survive_unwritable_stderr() {
    let stderr = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/full")
        .unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("ey468_one_garbled_backend_line_keeps_the_listing_and_selection")
        .arg("--nocapture")
        .stderr(stderr)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "recoverable garble with failed stderr: {stdout}"
    );
    assert!(
        stdout.contains("1 passed; 0 failed"),
        "the child exercised the real event handler: {stdout}"
    );
}

#[gpui::test]
fn atomicity_garbled_swap_releases_busy_and_retries_the_failed_destination(
    cx: &mut TestAppContext,
) {
    let (backend, mut requests) = Backend::test_lines();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    handle
        .update(cx, |shell, window, cx| {
            use crate::window::navigate::Step;
            assert_eq!(
                shell.step(0, Step::Open("/next".into()), window, cx),
                Ok(true)
            );
            shell.receive(0, Backend::test_wire_line("malformed"), window, cx);
            assert!(shell.panes[0].as_ref().unwrap().pane.busy());
        })
        .unwrap();
    cx.run_until_parked_with_frame();
    garbled::advance(cx, crate::window::startup::LISTING_WAIT_MS + 1);
    while requests().is_some() {}
    frame(cx, handle);
    handle
        .update(cx, |shell, window, cx| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert!(!pane.busy());
            assert_eq!(pane.state.kind, crate::pane::Kind::Error);
            assert_eq!(pane.state.target, "/next");
            assert!(shell.surfaces[0].facts(cx).unwrap().reload.is_some());
            shell.reload_folder(0, window, cx);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/next");
        })
        .unwrap();
    assert!(std::iter::from_fn(requests).any(|line| line.contains(r#""path":"/next""#)));
    handle
        .update(cx, |shell, window, cx| {
            use flea::protocol::{Reply, RowFacts};
            for reply in [
                Reply::Listed {
                    path: "/next".into(),
                    total: 1,
                },
                Reply::Rows {
                    start: 0,
                    rows: vec![RowFacts::default()],
                    listing: 3,
                },
            ] {
                shell.receive(0, crate::backend::Event::Reply(reply), window, cx);
            }
        })
        .unwrap();
    for _ in 0..12 {
        frame(cx, handle);
    }
    handle
        .update(cx, |shell, _, _| {
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert!(!pane.busy());
            assert_eq!((pane.path(), pane.held.total), ("/next", 1));
        })
        .unwrap();
}

fn crashing_child(path: &str, first: usize) -> std::io::Result<Backend> {
    let mut child = std::process::Command::new("sh");
    child.args([
        "-c",
        r#"
IFS= read -r first || exit 2
printf '{"t":"listed","path":"%s","n":1}\n' "$1"
printf '%s\n' '{"t":"rows","start":0,"listing":1,"rows":[{"n":"fixture.txt","d":false,"s":0,"m":0,"p":33188,"i":"text-plain"}]}'
while IFS= read -r line; do
    case "$line" in
        *fixture-crash*) exit 7;;
        *quit*) exit 0;;
    esac
done
"#,
        "fixture",
        path,
    ]);
    Backend::start_command(child, path.into(), None, first)
}

fn crash_and_drain(shell: &mut Shell, window: &mut gpui::Window, cx: &mut gpui::Context<Shell>) {
    use crate::backend::Event;
    let backend = shell.panes[0].as_ref().unwrap().backend.as_ref().unwrap();
    let replies = backend.replies.clone();
    backend.line(r#"{"c":"fixture-crash"}"#.into()).unwrap();
    loop {
        let event = replies.recv_blocking().unwrap();
        let drained = matches!(event, Event::Drained);
        shell.receive(0, event, window, cx);
        if drained {
            break;
        }
    }
    assert!(shell.panes[0].as_ref().unwrap().stopped);
    assert!(!shell.panes[0].as_ref().unwrap().pane.busy());
}

#[gpui::test]
fn atomicity_retry_and_open_place_respawn_a_crashed_child_with_a_circuit_breaker(
    cx: &mut TestAppContext,
) {
    use crate::{state::constructor_fixture::Services, window::navigate::Step};
    Backend::test_scope(cx);
    cx.update(|cx| {
        cx.set_global(Services {
            backend: |listing, _| crashing_child(&listing.path, listing.first),
            monitor: None,
        })
    });
    let backend = crashing_child("/files", 320).unwrap();
    backend.test_own(cx).unwrap();
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    handle.update(cx, crash_and_drain).unwrap();
    frame(cx, handle);
    handle
        .update(cx, |shell, _, cx| {
            assert!(shell.surfaces[0].facts(cx).unwrap().reload.is_some());
        })
        .unwrap();
    for (step, expected) in [
        (Step::Retry, "/files"),
        (Step::OpenPlace("/place".into()), "/place"),
        (Step::Reload, "/place"),
    ] {
        handle
            .update(cx, |shell, window, cx| {
                assert_eq!(shell.step(0, step, window, cx), Ok(true));
                let host = shell.panes[0].as_mut().unwrap();
                assert!(!host.stopped);
                // Feed real pipe replies on the deterministic GPUI test scheduler's thread.
                host.reader = None;
                let replies = host.backend.as_ref().unwrap().replies.clone();
                for _ in 0..2 {
                    let event = replies.recv_blocking().unwrap();
                    assert!(
                        matches!(event, crate::backend::Event::Reply(_)),
                        "{event:?}"
                    );
                    shell.receive(0, event, window, cx);
                }
            })
            .unwrap();
        cx.run_until_parked_with_frame();
        for _ in 0..12 {
            frame(cx, handle);
        }
        handle
            .update(cx, |shell, window, cx| {
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.pane.busy(), "listing for {expected} stayed pending");
                assert_eq!(host.pane.path(), expected);
                assert_eq!(host.pane.held.total, 1);
                crash_and_drain(shell, window, cx);
            })
            .unwrap();
    }
    handle
        .update(cx, |shell, window, cx| {
            assert_eq!(shell.step(0, Step::Retry, window, cx), Ok(false));
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.stopped);
            assert_eq!(
                host.failure.as_ref().unwrap().key,
                "window.backend_restart_limit"
            );
            assert_eq!(
                host.status.as_ref(),
                "The backend restarted too many times. Wait 10 seconds and retry."
            );
            let fixture = crate::dirwake::tests::scratch("restart-limit-locale");
            let german = fixture.path().join("de");
            std::fs::create_dir(&german).unwrap();
            std::fs::write(
                german.join("flea.json"),
                r#"{"window.backend_restart_limit":"Der Hintergrundprozess wurde zu oft neu gestartet. Bitte %1 Sekunden warten."}"#,
            )
            .unwrap();
            let mut paths = crate::test_catalogs::english_paths();
            paths.omarchy = fixture.path().join("omarchy");
            paths.catalogs.insert(0, fixture.path().to_owned());
            let catalog = flea::i18n::I18n::load_with_session(
                paths,
                vec![("LANG".into(), "de_DE.UTF-8".into())],
            );
            assert_eq!(catalog.language(), "de");
            shell.apply_locale(
                crate::window::locale::Snapshot {
                    revision: shell.locale.revision + 1,
                    catalog: std::sync::Arc::new(catalog),
                },
                cx,
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(
                host.status.as_ref(),
                "Der Hintergrundprozess wurde zu oft neu gestartet. Bitte 10 Sekunden warten."
            );
        })
        .unwrap();
}

#[gpui::test]
fn atomicity_closing_a_window_prevents_backend_respawn(cx: &mut TestAppContext) {
    use crate::window::lifecycle::Phase;
    let handle = open(cx);
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.lifecycle.attach(1));
            shell.lifecycle.drained(0);
            let host = shell.panes[0].as_mut().unwrap();
            host.backend = None;
            host.stopped = true;
            assert!(shell.lifecycle.begin_close());
            assert_eq!(shell.lifecycle.phase(), Phase::Draining);
            assert_eq!(
                shell.respawn_pane_backend(
                    0,
                    crate::window::navigate::Step::Open("/next".into()),
                    window,
                    cx
                ),
                Ok(false)
            );
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.backend.is_none());
            assert!(host.restarts.is_empty());
            shell.lifecycle.drained(1);
            assert_eq!(shell.lifecycle.phase(), Phase::Closed);
        })
        .unwrap();
}
