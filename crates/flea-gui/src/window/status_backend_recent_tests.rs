use super::{crash_and_drain, crashing_child, frame, Backend, TestAppContext};
use crate::{backend::Event, state::constructor_fixture::Services, window::navigate::Step};
use flea::{
    jsondoc,
    protocol::{Reply, RowFacts},
    ui_logic_rail_places::recent::Visit,
};

struct Requests {
    initial_path: String,
    next: Box<dyn FnMut() -> Option<String>>,
}
impl gpui::Global for Requests {}

const PATH: &str = "/tmp/recent-file.txt";

#[gpui::test]
fn stopped_recent_retry_restarts_and_lists_paths(cx: &mut TestAppContext) {
    recover(cx, Step::Retry, true);
}

#[gpui::test]
fn stopped_recent_reload_restarts_and_lists_paths(cx: &mut TestAppContext) {
    recover(cx, Step::Reload, true);
}

#[gpui::test]
fn stopped_recent_back_restarts_in_the_previous_folder(cx: &mut TestAppContext) {
    recover(cx, Step::Back, false);
}

fn listing_replies(path: &str, name: &str, listing: usize) -> [Reply; 2] {
    [
        Reply::Listed {
            path: path.into(),
            total: 1,
        },
        Reply::Rows {
            start: 0,
            rows: vec![RowFacts {
                name: name.into(),
                ..Default::default()
            }],
            listing,
        },
    ]
}

fn recover(cx: &mut TestAppContext, step: Step, stays_in_recent: bool) {
    Backend::test_scope(cx);
    cx.update(|cx| {
        cx.set_global(Services {
            backend: |listing, cx| {
                let (backend, next) = Backend::test_lines();
                cx.set_global(Requests {
                    initial_path: listing.path.clone(),
                    next: Box::new(next),
                });
                Ok(backend)
            },
            monitor: None,
        });
    });
    let backend = crashing_child("/files", 320).unwrap();
    backend.test_own(cx).unwrap();
    for _ in 0..2 {
        backend.replies.recv_blocking().unwrap();
    }
    let handle = cx.add_window(|_, cx| crate::state::tests::shell_with(backend, cx));
    handle
        .update(cx, |shell, window, cx| {
            shell.recent_open(
                0,
                vec![Visit {
                    path: PATH.into(),
                    stamp: "2026-12-13T00:00:00Z".into(),
                }],
                window,
                cx,
            );
            for reply in listing_replies("/", "old-recent-file.txt", 3) {
                let event = Event::test_answer(reply, &shell.panes[0].as_ref().unwrap().pane);
                shell.receive(0, event, window, cx);
            }
        })
        .unwrap();
    for _ in 0..12 {
        frame(cx, handle);
    }
    handle
        .update(cx, |shell, window, cx| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.recent.on);
            assert_eq!(host.pane.held.row(0).unwrap().name, "old-recent-file.txt");
            crash_and_drain(shell, window, cx);

            assert_eq!(shell.step(0, step, window, cx), Ok(true));
            let host = shell.panes[0].as_ref().unwrap();
            assert!(!host.stopped);
            assert!(host.failure.is_none());
            assert!(host.error.is_none());
            assert_eq!(host.recent.on, stays_in_recent);

            let requests = cx.global_mut::<Requests>();
            let lines = std::iter::from_fn(&mut requests.next)
                .map(|line| jsondoc::parse(&line).unwrap())
                .collect::<Vec<_>>();
            if stays_in_recent {
                assert_eq!(requests.initial_path, "/");
                let request = lines
                    .iter()
                    .find(|line| line.get("c").and_then(jsondoc::Json::as_str) == Some("listpaths"))
                    .expect("the restarted reader must be asked for Recent paths");
                assert_eq!(
                    request.get("paths"),
                    Some(&jsondoc::Json::Arr(vec![jsondoc::Json::Str(PATH.into()),]))
                );
                assert!(lines
                    .iter()
                    .all(|line| { line.get("c").and_then(jsondoc::Json::as_str) != Some("list") }));
            } else {
                assert_eq!(requests.initial_path, "/files");
            }

            let path = if stays_in_recent { "/" } else { "/files" };
            let output = host.backend.as_ref().unwrap().test_output();
            for reply in listing_replies(path, "recent-file.txt", 1) {
                output
                    .try_send(Event::test_answer(reply, &host.pane))
                    .unwrap();
            }
        })
        .unwrap();
    for _ in 0..12 {
        frame(cx, handle);
    }
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            let pane = &host.pane;
            assert!(!pane.busy());
            assert_eq!(pane.state.kind, crate::pane::Kind::Ready);
            assert_eq!(pane.path(), if stays_in_recent { "/" } else { "/files" });
            assert_eq!(pane.held.total, 1);
            let list = host.list.borrow();
            assert_eq!(list.drawn_rows.row(0).unwrap().name, "recent-file.txt");
            assert_eq!(host.recent.on, stays_in_recent);
        })
        .unwrap();
}
