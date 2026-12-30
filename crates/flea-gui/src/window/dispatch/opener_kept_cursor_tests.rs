use super::{asked, launched, quit, row, shell};
use crate::{
    backend::{Backend, Event},
    pane::requests::WindowRequest,
    state::Shell,
    window::dispatch::{rename_tests::draw, test_shell::land_on},
};
use flea::protocol::{Reply, RowFacts};
use gpui::{Entity, TestAppContext, VisualTestContext};

const TOTAL: usize = 500;
const LISTING: usize = 2;

fn item(index: usize) -> RowFacts {
    let mut facts = if index == 0 {
        row("first.png", false)
    } else {
        row(&format!("file-{index:06}.png"), false)
    };
    facts.icon = "image-x-generic".into();
    facts
}

fn keep(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> impl FnMut() -> Option<String> + use<> {
    let (backend, read) = Backend::test_window_lines();
    shell.update(cx, |shell, _| {
        let data = &mut shell.launch.settings.data;
        *data = flea::uistate::patched(
            data,
            &flea::jsondoc::parse(r#"{"scrollKeepsCursor":true}"#).unwrap(),
        )
        .unwrap();
        shell.sync_scroll_keeps_cursor();
        shell.panes[0].as_mut().unwrap().backend = Some(backend);
    });
    read
}

fn reload_folder(shell: &Entity<Shell>, cx: &mut VisualTestContext, total: usize) {
    cx.simulate_keystrokes("f5");
    let first = shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.first_count()
    });
    land_on(
        shell,
        cx,
        0,
        "/files",
        (0..first).map(item).collect(),
        total,
        LISTING,
    );
}

fn receive(shell: &Entity<Shell>, cx: &mut VisualTestContext, event: Event) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.receive(0, event, window, cx)));
    cx.run_until_parked();
}

fn request(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> WindowRequest {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        let pending = pane.requests.outstanding.expect("bounded window requested");
        assert!(pending.count < pane.held.total);
        pending
    })
}

fn supply_rows(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    generation: Option<usize>,
    start: usize,
    count: usize,
    listing: usize,
) {
    let reply = Reply::Rows {
        start,
        listing,
        rows: (start..start + count).map(item).collect(),
    };
    let event = match generation {
        Some(generation) => Event::Session { generation, reply },
        None => Event::Reply(reply),
    };
    receive(shell, cx, event);
}

fn scroll(shell: &Entity<Shell>, cx: &mut VisualTestContext, y: f32) {
    shell.update(cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        host.pane.scroll_to(y);
        host.input
            .scrolled(host.pane.scroll_y, &mut host.pane.cursor);
        assert_eq!(host.pane.cursor, 0);
    });
    draw(cx);
}

fn wheel_to_bottom(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
            let event = gpui::ScrollEvent {
                position: frame.bounds.center(),
                delta: gpui::ScrollDelta::Lines(gpui::point(0., -(TOTAL as f32))),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
                ..Default::default()
            };
            shell.pointer_wheel(0, &event, window, cx);
        });
    });
    cx.advance_clock(std::time::Duration::from_millis(500));
    draw(cx);
}

fn assert_evicted(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.cursor, 0);
        assert!(pane.held.row(0).is_none());
    });
}

fn answer_window(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    generation: Option<usize>,
    total: usize,
) {
    let WindowRequest {
        start,
        count,
        listing,
    } = request(shell, cx);
    supply_rows(
        shell,
        cx,
        generation,
        start,
        count.min(total - start),
        listing,
    );
}

#[gpui::test]
fn kept_cursor_preview_rename_and_menu_keys_work_after_the_first_row_is_evicted(
    cx: &mut TestAppContext,
) {
    for key in ["space", "f2", "m", "c"] {
        let (shell, mut visual, _, _keep) = shell(cx);
        let _read = keep(&shell, &mut visual);
        reload_folder(&shell, &mut visual, TOTAL);
        wheel_to_bottom(&shell, &mut visual);
        answer_window(&shell, &mut visual, None, TOTAL);
        assert_evicted(&shell, &mut visual);

        visual.simulate_keystrokes(key);
        assert_eq!(request(&shell, &mut visual).start, 0, "{key}");
        answer_window(&shell, &mut visual, None, TOTAL);
        draw(&mut visual);
        shell.read_with(&visual, |shell, cx| {
            assert!(!shell.open_selection_parked(0));
            match key {
                "space" => assert!(shell.quick_look_open(cx)),
                "f2" => {
                    let edit = shell.rename.edit.as_ref().expect("the rename editor opens");
                    assert_eq!(edit.source, "/files/first.png");
                    assert!(
                        edit.line.frame.is_some(),
                        "the cursor row is revealed and the editor paints"
                    );
                }
                _ => {
                    let menu = shell.menu.captured.as_ref().expect("cursor menu starts");
                    assert_eq!(menu.rows, [0]);
                    if key == "c" {
                        assert_eq!(shell.menu.flyout, Some("copyAs"));
                    }
                }
            }
        });
        assert!(launched().is_empty());
        quit(&shell, &mut visual);
    }
}

#[gpui::test]
fn kept_cursor_enter_is_retired_when_settings_takes_input(cx: &mut TestAppContext) {
    for by_key in [false, true] {
        let (shell, mut visual, _, _keep) = shell(cx);
        let _read = keep(&shell, &mut visual);
        reload_folder(&shell, &mut visual, TOTAL);
        scroll(&shell, &mut visual, f32::MAX);
        answer_window(&shell, &mut visual, None, TOTAL);
        assert_evicted(&shell, &mut visual);

        visual.simulate_keystrokes("enter");
        assert!(shell.read_with(&visual, |shell, _| shell.open_selection_parked(0)));
        if by_key {
            visual.simulate_keystrokes("ctrl-,");
        } else {
            visual
                .update(|window, cx| shell.update(cx, |shell, cx| shell.open_settings(window, cx)));
        }
        shell.read_with(&visual, |shell, _| {
            assert!(shell.settings.opened);
            assert_eq!(shell.open_selection_parked(0), !by_key);
        });
        answer_window(&shell, &mut visual, None, TOTAL);
        assert!(launched().is_empty());
        assert!(!shell.read_with(&visual, |shell, _| shell.open_selection_parked(0)));
        quit(&shell, &mut visual);
    }
}

#[gpui::test]
fn kept_cursor_page_forward_shares_large_marks_and_fetches_by_indexed_match_position(
    cx: &mut TestAppContext,
) {
    use std::rc::Rc;
    for (ranked, marks) in [(false, 1), (false, 100_000), (true, 1), (true, 100_000)] {
        let (shell, mut visual, _, _keep) = shell(cx);
        let _read = keep(&shell, &mut visual);
        let total = 200_000;
        reload_folder(&shell, &mut visual, total);
        let mut matches: Vec<_> = (0..total).step_by(2).collect();
        if ranked {
            matches.rotate_left(31_000);
        }
        let cursor = matches[matches.len() - 2];
        let (selection, owners) = shell.update(&mut visual, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            host.filter.shown = Some(matches.into());
            host.input.set_shown(host.filter.shown.clone());
            *host.selected = (0..marks).collect();
            host.input.selection.changed(&host.selected);
            host.pane.cursor = cursor;
            let selection = host.input.selection.snapshot.clone().unwrap();
            let owners = Rc::strong_count(&selection);
            (selection, owners)
        });

        visual.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.key(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("right").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    window,
                    cx,
                );
                assert_eq!(
                    Rc::strong_count(&selection),
                    owners + 1,
                    "the wait shares the selected rows"
                );
            });
        });
        let WindowRequest { start, count, .. } = request(&shell, &mut visual);
        assert!((start..start + count).contains(&cursor));
        assert!(count <= 350, "the request is bounded by the viewport");
        assert_eq!(asked(&shell, &mut visual), "/files");
        assert!(launched().is_empty());
        quit(&shell, &mut visual);
    }
}

#[path = "opener_kept_query_tests.rs"]
mod queries;
