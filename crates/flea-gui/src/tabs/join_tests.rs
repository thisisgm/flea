use crate::{backend::Backend, ipc::server::Event, state::tests::shell_with};
use flea::ipc::wire::{Reply, Request};
use gpui::{AppContext, KeyDownEvent, Keystroke, TestAppContext};

pub(super) fn read(
    shell: &mut crate::state::Shell,
    function: &str,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<crate::state::Shell>,
) -> Reply {
    let (answer, receive) = std::sync::mpsc::sync_channel(1);
    shell.ipc(
        Event::Call {
            request: Request::Call {
                target: "flea".into(),
                function: function.into(),
                arguments: vec![],
            },
            answer,
        },
        window,
        cx,
    );
    receive.try_recv().unwrap().reply
}

#[gpui::test]
fn u25_native_tab_actions_reach_the_mounted_strip(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let mut cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let entity = cx.new(|cx| shell_with(backend, cx));
        entity.update(cx, |shell, cx| {
            assert_eq!(read(shell, "tabCount", window, cx), Reply::value("1"));
            key(shell, "t", window, cx);
            assert_eq!(read(shell, "tabCount", window, cx), Reply::value("2"));
            assert_eq!(read(shell, "tabIndex", window, cx), Reply::value("1"));
            assert!(shell.has_tabs());
        });
    });
}

pub(super) fn key(
    shell: &mut crate::state::Shell,
    chord: &str,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<crate::state::Shell>,
) {
    let mut keystroke = Keystroke::parse_with_os(chord, gpui::OperatingSystem::Linux).unwrap();
    if !keystroke.modifiers.control {
        keystroke.key_char = Some(keystroke.key.clone());
    }
    shell.key(
        &KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        },
        window,
        cx,
    );
}

pub(super) fn land(
    shell: &mut crate::state::Shell,
    path: &str,
    names: &[(&str, bool)],
    listing: usize,
    window: &mut gpui::Window,
    cx: &mut gpui::Context<crate::state::Shell>,
) {
    use crate::backend::Event as BackendEvent;
    use flea::protocol::{Reply, RowFacts};
    shell.receive(
        0,
        BackendEvent::Reply(Reply::Listed {
            path: path.into(),
            total: names.len(),
        }),
        window,
        cx,
    );
    shell.receive(
        0,
        BackendEvent::Reply(Reply::Rows {
            start: 0,
            rows: names
                .iter()
                .map(|(name, dir)| RowFacts {
                    name: (*name).into(),
                    dir: *dir,
                    ..RowFacts::default()
                })
                .collect(),
            listing,
        }),
        window,
        cx,
    );
    let host = shell.panes[0].as_mut().unwrap();
    if host.pane.busy() {
        host.pane.tick(host.pane.now() + 1000);
        host.changed(&shell.locale);
        shell.tab_landed(0, window, cx);
    }
}

#[gpui::test]
fn u25_cursor_folder_chord_refuses_files_and_restores_the_departed_cursor(cx: &mut TestAppContext) {
    use std::rc::Rc;
    let (backend, _requests) = Backend::test_channel();
    let mut cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let entity = cx.new(|cx| shell_with(backend, cx));
        entity.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            let held = Rc::get_mut(&mut host.pane.held).unwrap();
            held.total = 3;
            held.rows = vec![
                flea::protocol::RowFacts {
                    name: "alpha".into(),
                    dir: true,
                    ..Default::default()
                },
                flea::protocol::RowFacts {
                    name: "note.txt".into(),
                    ..Default::default()
                },
                flea::protocol::RowFacts {
                    name: "beta".into(),
                    dir: true,
                    ..Default::default()
                },
            ];
            host.pane.cursor = 1;
            key(shell, "ctrl-enter", window, cx);
            assert_eq!(shell.strip.tabs[0].count(), 1);
            assert_eq!(
                shell.strip.notice[0].text,
                shell.locale.catalog.tr("tabs.only_folder")
            );
            shell.panes[0].as_mut().unwrap().pane.cursor = 2;
            key(shell, "ctrl-enter", window, cx);
            assert_eq!(shell.strip.tabs[0].count(), 2);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.place(), "/files/beta");
            land(shell, "/files/beta", &[], 3, window, cx);
            key(shell, "ctrl-pageup", window, cx);
            land(
                shell,
                "/files",
                &[("alpha", true), ("note.txt", false), ("beta", true)],
                4,
                window,
                cx,
            );
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 2);
            assert_eq!(shell.strip.tabs[0].current(), 0);
        });
    });
}

#[gpui::test]
fn u25_reorder_lists_nothing_and_count_refusals_preserve_state(cx: &mut TestAppContext) {
    let (backend, _requests) = Backend::test_channel();
    let mut cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let entity = cx.new(|cx| shell_with(backend, cx));
        entity.update(cx, |shell, cx| {
            key(shell, "w", window, cx);
            assert_eq!(shell.strip.tabs[0].count(), 1);
            assert_eq!(
                shell.strip.notice[0].text,
                shell.locale.catalog.tr("tabs.last_tab")
            );
            key(shell, "t", window, cx);
            assert!(shell.strip.notice[0].text.is_empty());
            key(shell, "t", window, cx);
            let lists = shell.panes[0].as_ref().unwrap().pane.list_requests;
            let identity = shell.strip.tabs[0].tabs.as_ref().unwrap().items[2].identity;
            key(shell, "{", window, cx);
            assert_eq!(shell.strip.tabs[0].current(), 1);
            assert_eq!(
                shell.strip.tabs[0].tabs.as_ref().unwrap().items[1].identity,
                identity
            );
            key(shell, "}", window, cx);
            assert_eq!(shell.strip.tabs[0].current(), 2);
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.list_requests, lists);
            for _ in 3..9 {
                key(shell, "t", window, cx);
            }
            let before = shell.strip.tabs[0].tabs.clone();
            key(shell, "t", window, cx);
            assert_eq!(shell.strip.tabs[0].tabs, before);
            assert_eq!(
                shell.strip.notice[0].text,
                shell.locale.catalog.tr("tabs.most")
            );
        });
    });
}

#[gpui::test]
fn u25_strip_pointer_reads_painted_geometry_and_middle_closes(cx: &mut TestAppContext) {
    use gpui::{point, px, Modifiers, MouseButton};
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.update(|window, cx| shell.update(cx, |shell, cx| key(shell, "t", window, cx)));
    cx.run_until_parked_with_frame();
    let (centre, writes) = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let bounds = shell
                .strip
                .bounds
                .get()
                .expect("the actual painter recorded its strip");
            assert_eq!(f32::from(bounds.origin.y), 30.);
            assert_eq!(
                read(shell, "tabBarVisible", window, cx),
                Reply::value("true")
            );
            let label = shell.locale.catalog.tr("tabs.home");
            use crate::ipc::Adapter;
            let centre = shell
                .tab_adapter(&label)
                .call("tabCentre", &["0".into()])
                .unwrap();
            let parts: Vec<f32> = centre
                .stdout
                .split_whitespace()
                .map(|part| part.parse().unwrap())
                .collect();
            (
                point(px(parts[0]), px(parts[1])),
                shell.strip.remember.writes,
            )
        })
    });
    cx.simulate_mouse_down(centre, MouseButton::Middle, Modifiers::default());
    cx.simulate_mouse_up(centre, MouseButton::Middle, Modifiers::default());
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.strip.tabs[0].count(), 1);
            assert_eq!(
                read(shell, "tabBarVisible", window, cx),
                Reply::value("false")
            );
            assert!(shell.strip.bounds.get().is_none());
            assert_eq!(shell.strip.remember.writes, writes + 1);
        })
    });
}

#[test]
fn u25_last_folder_reopen_chooses_saved_index_and_named_launch_ignores_it() {
    use crate::window::startup::{Arguments, Launch, Settings};
    let settings = || {
        Settings::from_json(flea::jsondoc::parse(r#"{"startIn":"last","lastPath":"/old","lastTabs":{"paths":["/one","/two"],"index":1}}"#).unwrap())
    };
    let reopened = Launch::resolve(settings(), Arguments::default(), "/home/test");
    assert_eq!(reopened.paths[0], "/two");
    assert_eq!(reopened.tabs.unwrap().index, 1);
    let named = Launch::resolve(
        settings(),
        Arguments {
            path: Some("/named".into()),
            select: None,
        },
        "/home/test",
    );
    assert!(named.tabs.is_none());
    assert_eq!(named.paths[0], "/named");
}

#[path = "join_transfer_tests.rs"]
mod transfers;

#[path = "join_tests_later_navigation_and_drop.rs"]
mod later_navigation_and_drop;

#[path = "atomic_tests.rs"]
mod atomic;
#[path = "catcher_tests.rs"]
mod catcher_tests;
#[path = "fix2_tests.rs"]
mod fix2_tests;
#[path = "notice_tests.rs"]
mod notice_tests;
