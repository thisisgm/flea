use super::*;
use crate::{input::Frame, window::startup::View};
use gpui::{point, px, size, Bounds, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
use std::rc::Rc;

const OUTSIDE: usize = 400;

fn land_with_pending_mark(
    shell: &mut Shell,
    lines: &mut impl FnMut() -> Option<String>,
    selected: Vec<usize>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> u64 {
    shell.view = View::List;
    mount_listing(shell, window, cx);
    let host = shell.panes[0].as_mut().unwrap();
    let count = host.pane.first_count();
    set_total(&mut host.pane, 1000);
    host.selected = selected;
    invert(shell, 3, window, cx);
    assert_eq!(paths_before_sort(lines).len(), 1);
    shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
    assert_eq!(sorts(lines).len(), 1);
    landed(shell, 4, 1000, sorted_window(count), window, cx);
    let wire = commands(lines, "locate");
    assert_eq!(wire.len(), 1);
    assert!(shell.panes[0].as_ref().unwrap().nav.has_pending_locate());
    id(&wire[0])
}

#[gpui::test]
fn row_actions_wait_for_the_locate_even_with_visible_marks(cx: &mut TestAppContext) {
    for marked in [vec![OUTSIDE], vec![0, OUTSIDE]] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let locate_id = land_with_pending_mark(shell, &mut lines, marked, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.pane.cursor, 1);
                assert_eq!(host.pane.held.row(1).unwrap().name, "small");
                for (action, chord) in [
                    ("carry", "X"),
                    ("trash", "Delete"),
                    ("deletePermanently", "Delete"),
                    ("open", "Return"),
                    ("rename", "F2"),
                ] {
                    key(shell, action, chord, window, cx);
                }
                assert!(shell.carry_lift(window, cx));
                assert!(!shell.carry_pending(0, window, cx));
                assert!(shell.rename.edit.is_none());
                assert!(!std::iter::from_fn(&mut lines).any(|line| {
                    ["paths", "trash", "menuaction", "list", "peek"]
                        .iter()
                        .any(|verb| line.contains(&format!(r#""c":"{verb}""#)))
                }));
                shell.receive(0, locate(locate_id, "/files/outside", OUTSIDE), window, cx);
                assert!(shell.panes[0].as_ref().unwrap().selected.contains(&OUTSIDE));
            })
        });
    }
}

#[gpui::test]
fn trash_cannot_overtake_a_queued_move(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            set_total(&mut host.pane, 1000);
            invert(shell, 3, window, cx);
            assert_eq!(sorts(&mut lines).len(), 1);
            key(shell, "cursorLast", "End", window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.input.has_queued());
            assert_eq!(host.pane.cursor, 0);

            key(shell, "trash", "Delete", window, cx);
            assert!(commands(&mut lines, "trash").is_empty());
            landed(shell, 4, 1000, sorted_window(count), window, cx);
            assert!(commands(&mut lines, "trash").is_empty());
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.cursor, 999);
            assert!(!host.input.has_queued());
        })
    });
}

#[gpui::test]
fn escape_clears_queued_toggle_without_climbing(cx: &mut TestAppContext) {
    let (backend, mut lines) = Backend::test_lines();
    let cx = cx.add_empty_window();
    let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            shell.launch.settings.data =
                flea::jsondoc::parse(r#"{"keys":"default","escapeUp":true}"#).unwrap();
            mount_listing(shell, window, cx);
            let host = shell.panes[0].as_mut().unwrap();
            let count = host.pane.first_count();
            set_total(&mut host.pane, 1000);
            invert(shell, 3, window, cx);
            assert_eq!(sorts(&mut lines).len(), 1);
            key(shell, "cursorLast", "End", window, cx);
            key(shell, "toggleSelect", "v", window, cx);
            assert!(shell.escape_climbs());
            key(shell, "escape", "Escape", window, cx);
            assert!(commands(&mut lines, "list").is_empty());

            landed(shell, 4, 1000, sorted_window(count), window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!(host.pane.place(), PATH);
            assert_eq!(host.pane.cursor, 999);
            assert!(host.selected.is_empty());
            assert!(!host.input.has_queued());
        })
    });
}

#[gpui::test]
fn pointer_replacement_discards_pending_marks(cx: &mut TestAppContext) {
    for (button, y, expected) in [
        (MouseButton::Left, 10., vec![0]),
        (MouseButton::Left, 90., vec![]),
        (MouseButton::Right, 10., vec![]),
    ] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                let locate_id =
                    land_with_pending_mark(shell, &mut lines, vec![0, OUTSIDE], window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                assert_eq!(host.selected, [1]);
                host.drawn_view = Some(View::List);
                host.drawn_list = true;
                host.input.frame = Some(Frame {
                    bounds: Bounds::new(point(px(0.), px(0.)), size(px(300.), px(120.))),
                    row: 24.,
                    lane: 0.,
                    content: 48.,
                    scroll: 0.,
                    listing: 4,
                    total: 2,
                    columns: 1,
                    cell_width: 300.,
                    grow: Default::default(),
                    cell_origin: (0., 0.),
                });
                let position = point(px(40.), px(y));
                let down = MouseDownEvent {
                    button,
                    position,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                };
                if button == MouseButton::Right {
                    shell.menu_pointer_open(0, &down, window, cx);
                } else {
                    shell.pointer_down(0, &down, window, cx);
                    shell.pointer_up(
                        0,
                        &MouseUpEvent {
                            button,
                            position,
                            modifiers: Modifiers::none(),
                            click_count: 1,
                        },
                        window,
                        cx,
                    );
                }
                assert_eq!(shell.panes[0].as_ref().unwrap().selected, expected);
                shell.receive(0, locate(locate_id, "/files/outside", OUTSIDE), window, cx);
                assert_eq!(shell.panes[0].as_ref().unwrap().selected, expected);
            })
        });
    }
}

fn refused(path: &str) -> Event {
    Event::Refused {
        operation: "paths".into(),
        path: path.into(),
        message: "row unavailable".into(),
        mode: 0,
    }
}

#[gpui::test]
fn reload_waits_for_bulk_rename_to_release_paths(cx: &mut TestAppContext) {
    for refuse in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                let host = shell.panes[0].as_mut().unwrap();
                let count = host.pane.first_count();
                set_total(&mut host.pane, 1000);
                host.selected = vec![0, OUTSIDE];
                assert!(shell.rename_open(0, 0, window, cx));
                assert_eq!(shell.rename.paths, Some(0));
                assert_eq!(commands(&mut lines, "paths").len(), 1);

                key(shell, "reload", "F5", window, cx);
                assert!(lines().is_none());
                let answer = if refuse {
                    refused("/files/outside")
                } else {
                    Event::Paths(vec!["/files/small".into(), "/files/outside".into()])
                };
                shell.receive(0, answer, window, cx);
                assert_eq!(shell.rename.paths, None);
                let requests = paths_before_sort(&mut lines);
                assert_eq!(requests.len(), 1);
                assert_eq!(
                    requests[0].get("rows").and_then(Json::as_array),
                    Some([Json::Num(OUTSIDE.to_string())].as_slice())
                );

                shell.receive(0, Event::Paths(vec!["/files/outside".into()]), window, cx);
                assert_eq!(commands(&mut lines, "list").len(), 1);
                let mut rows = sorted_window(count);
                rows[2].name = "outside".into();
                landed(shell, 4, 1000, rows, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert_eq!(host.selected, [1, 2]);
                assert_eq!(host.pane.held.row(2).unwrap().name, "outside");
                assert!(!host.nav.gate.paths_pending);
            })
        });
    }
}

#[gpui::test]
fn gallery_paths_release_retries_owed_size_order(cx: &mut TestAppContext) {
    for refuse in [false, true] {
        let (backend, mut lines) = Backend::test_lines();
        let cx = cx.add_empty_window();
        let entity = cx.update(|_, cx| cx.new(|cx| shell_with(backend, cx)));
        cx.update(|window, cx| {
            entity.update(cx, |shell, cx| {
                mount_listing(shell, window, cx);
                shell.opener[0].launch = |_| (Some(0), String::new());
                let host = shell.panes[0].as_mut().unwrap();
                let mut image = row("photo.png", false, 5);
                image.icon = "image-x-generic".into();
                let mut rows = host.pane.held.rows.clone();
                rows.push(image);
                host.pane.held = Rc::new(Held {
                    listing: 3,
                    total: 3,
                    start: 0,
                    rows,
                });
                host.pane.cursor = 2;

                key(shell, "open", "Return", window, cx);
                let requests = commands(&mut lines, "paths");
                assert_eq!(requests.len(), 1);
                assert_eq!(requests[0].get("images").and_then(Json::as_f64), Some(2.));
                let host = shell.panes[0].as_mut().unwrap();
                assert!(host.nav.gate.paths_pending);
                let now = host.pane.now();
                host.nav.watch.owe(now);
                assert!(!host.nav.fire_watch(&mut host.pane, &host.selected, now));
                assert!(host.nav.watch.due.is_none());
                invert(shell, 3, window, cx);
                assert!(sorts(&mut lines).is_empty());
                let answer = if refuse {
                    refused("paths")
                } else {
                    Event::Paths(vec!["/files/photo.png".into()])
                };
                shell.receive(0, answer, window, cx);
                let host = shell.panes[0].as_ref().unwrap();
                assert!(!host.nav.gate.paths_pending);
                assert!(host.nav.watch.due.is_some());
                let requests = sorts(&mut lines);
                assert_eq!(requests.len(), 1);
                assert_eq!(
                    requests[0].get("anchor").and_then(Json::as_str),
                    Some("/files/photo.png")
                );
                assert_eq!(
                    requests[0].get("settle").and_then(Json::as_bool),
                    Some(true)
                );
            })
        });
    }
}
