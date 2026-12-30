//! Issue 1130: launching the GPUI Shell on trash:/// opens TrashPane directly over Home.
use super::join_tests::{answer, state};
use crate::{
    backend::Backend,
    state::{
        constructor_fixture::{NoSettingsWorker, Services},
        Shell,
    },
    window::{
        locale,
        root::Root,
        startup::{Arguments, Launch, Settings},
    },
};
use gpui::{AppContext, TestAppContext};
use std::sync::{Arc, Mutex};

fn launch_with_capture(
    cx: &mut TestAppContext,
    settings_json: &str,
    raw_arg: &str,
    home: &str,
) -> (gpui::WindowHandle<Root>, Arc<Mutex<Vec<String>>>) {
    let sent = Arc::new(Mutex::new(Vec::<String>::new()));
    let captured = Arc::clone(&sent);
    // Keep backend senders alive and drain requests onto `captured` through a dedicated service hook.
    cx.update(|cx| {
        cx.set_global(NoSettingsWorker);
        cx.set_global(CapturedLog(captured));
        cx.set_global(Services {
            backend: |listing, cx| {
                let log = Arc::clone(&cx.global::<CapturedLog>().0);
                log.lock()
                    .unwrap()
                    .push(format!("START_LIST:{}", listing.path));
                let (backend, requests) = Backend::test_channel();
                cx.on_release(move |_, _| drop(requests)).detach();
                Ok(backend)
            },
            monitor: None,
        });
    });
    let args = Arguments::parse([raw_arg.to_owned()].into_iter()).unwrap();
    let settings = Settings::from_json(flea::uistate::from_file(settings_json));
    let launch = Launch::resolve(settings, args, home);
    let (_tx, events) = async_channel::unbounded();
    let locale = locale::Snapshot {
        revision: 1,
        catalog: Arc::new(crate::test_catalogs::english()),
    };
    let window = cx.add_window(|window, cx| {
        let shell = cx.new(|cx| Shell::new(launch, locale, events, window, cx));
        Root { shell }
    });
    (window, sent)
}

struct CapturedLog(Arc<Mutex<Vec<String>>>);
impl gpui::Global for CapturedLog {}

#[gpui::test]
fn trash_uri_startup_opens_trash_directly_over_home_without_listing_trash_path(
    cx: &mut TestAppContext,
) {
    let home = "/home/trash-test";
    let (window, log) = launch_with_capture(cx, "{}", "trash:///", home);
    let (opened, covered, bg_path, trash_req_id) = window
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            let opened = shell.trash_opened(cx);
            let covered = shell.slots.covers[0].is_some();
            let bg_path = shell.launch.paths[0].clone();
            let id = shell
                .trash
                .as_ref()
                .map(|host| host.pane.read(cx).view().request_id)
                .unwrap_or(0);
            (opened, covered, bg_path, id)
        })
        .unwrap();
    assert!(opened, "trash:/// must open TrashPane directly at startup");
    assert!(
        covered,
        "TrashPane must cover the pane from the first frame without flashing Home"
    );
    assert_eq!(bg_path, home, "background folder must initialize to Home");
    assert!(
        trash_req_id > 0,
        "startup must issue a trashbrowse list request"
    );
    let starts = log.lock().unwrap().clone();
    assert_eq!(
        starts,
        vec![format!("START_LIST:{home}")],
        "backend must never receive trash:/// as a directory list path"
    );

    // Home finishing in the background must keep Trash open and covered, and warm IPC.
    window
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                shell.receive(
                    0,
                    crate::backend::Event::Reply(flea::protocol::Reply::Listed {
                        path: home.into(),
                        total: 0,
                    }),
                    window,
                    cx,
                );
                shell.receive(
                    0,
                    crate::backend::Event::Reply(flea::protocol::Reply::Rows {
                        start: 0,
                        rows: Vec::new(),
                        listing: 1,
                    }),
                    window,
                    cx,
                );
                assert!(
                    shell.trash_opened(cx) && shell.slots.covers[0].is_some(),
                    "background Home listing must not uncover or close Trash"
                );
            });
        })
        .unwrap();

    answer(
        cx,
        window,
        "list",
        r#", "total":1,"start":0,"present":["trash:///old.txt"],"rows":[{"uri":"trash:///old.txt","original":"/home/trash-test/old.txt","identity":"id-old","size":12,"deleted":"2026-05-01T10:00:00"}]"#,
    );
    let snap = state(cx, window);
    assert_eq!(
        snap.get("opened").and_then(flea::jsondoc::Json::as_bool),
        Some(true)
    );
    assert_eq!(
        snap.get("total").and_then(flea::jsondoc::Json::as_f64),
        Some(1.0)
    );

    // Leaving Trash returns cleanly to Home with zero error banner.
    let (after_open, after_covered, pane_path, pane_error) = window
        .update(cx, |root, window, cx| {
            root.shell.update(cx, |shell, cx| {
                assert!(shell.trash_escape("escape", window, cx));
                let pane = shell.panes[0].as_ref().unwrap();
                (
                    shell.trash_opened(cx),
                    shell.slots.covers[0].is_some(),
                    pane.path.clone(),
                    pane.error.clone(),
                )
            })
        })
        .unwrap();
    assert!(!after_open, "Escape must leave Trash");
    assert!(!after_covered, "Trash cover must clear on leave");
    assert_eq!(pane_path, home, "leaving Trash must land on Home");
    assert!(
        pane_error.is_none(),
        "no error banner on Home: {pane_error:?}"
    );
}

#[gpui::test]
fn case_insensitive_and_dual_view_trash_uris_open_trash_on_focused_side(cx: &mut TestAppContext) {
    let home = "/home/dual-trash";
    for raw in ["trash://", "TRASH:///", "Trash:///?sort=date"] {
        let args = Arguments::parse([raw.to_owned()].into_iter()).unwrap();
        let settings = Settings::from_json(flea::uistate::from_file(
            r#"{"startIn":"last","lastTabs":{"paths":["/saved/a","/saved/b"],"index":1}}"#,
        ));
        let launch = Launch::resolve(settings, args, home);
        assert_eq!(launch.paths[0], home, "{raw}");
        assert!(
            launch.tabs.is_none(),
            "{raw} must not restore lastTabs over Trash"
        );
    }

    let (window, log) = launch_with_capture(
        cx,
        r#"{"view":"dual","dual":{"paths":["/left","/right"],"focus":1}}"#,
        "TRASH://",
        home,
    );
    let (opened, left_covered, right_covered, paths) = window
        .update(cx, |root, _, cx| {
            let shell = root.shell.read(cx);
            (
                shell.trash_opened(cx),
                shell.slots.covers[0].is_some(),
                shell.slots.covers[1].is_some(),
                shell.launch.paths.clone(),
            )
        })
        .unwrap();
    assert!(opened, "TRASH:// must open Trash in Dual view");
    assert!(!left_covered, "unfocused side keeps its folder");
    assert!(right_covered, "focused side opens Trash immediately");
    assert_eq!(paths, ["/left", home]);
    let starts = log.lock().unwrap().clone();
    assert!(
        !starts.iter().any(|entry| entry.contains("trash:")),
        "never list trash:// as a folder: {starts:?}"
    );
}
