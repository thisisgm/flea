use super::*;

#[gpui::test]
fn watched_refresh_waits_for_cursor_keys_and_a_wheel_at_the_boundary(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent, TouchPhase};
    use std::time::Duration;

    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let before = lists(&shell, cx);
    receive(
        &shell,
        cx,
        BackendEvent::Changed {
            path: "/files".into(),
        },
    );
    cx.executor().advance_clock(Duration::from_millis(350));
    key(cx, "up");
    cx.executor().advance_clock(Duration::from_millis(50));
    draw(cx);
    assert_eq!(lists(&shell, cx), before);

    cx.executor().advance_clock(Duration::from_millis(500));
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
            let position = frame.bounds.center();
            shell.pointer_wheel(
                0,
                &ScrollEvent {
                    position,
                    delta: ScrollDelta::Lines(point(0., 3.)),
                    modifiers: Default::default(),
                    touch_phase: TouchPhase::Moved,
                    source: gpui::ScrollSource::Pointer,
                },
                window,
                cx,
            );
        });
    });
    cx.executor().advance_clock(Duration::from_millis(599));
    draw(cx);
    assert_eq!(lists(&shell, cx), before);
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    assert_eq!(lists(&shell, cx), before + 1);
    close(&shell, cx);
}

#[gpui::test]
fn boundary_wheels_with_the_same_hover_emit_no_more_shell_notifications(cx: &mut TestAppContext) {
    use gpui::{point, ScrollDelta, ScrollEvent};
    use std::{cell::Cell, rc::Rc};

    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let changes = Rc::new(Cell::new(0));
    let heard = Rc::clone(&changes);
    let _watch = cx.update(|_, app| app.observe(&shell, move |_, _| heard.set(heard.get() + 1)));
    let spin = |cx: &mut VisualTestContext, y| {
        cx.update(|window, app| {
            shell.update(app, |shell, cx| {
                let frame = shell.panes[0].as_ref().unwrap().input.frame.unwrap();
                shell.pointer_wheel(
                    0,
                    &ScrollEvent {
                        position: frame.bounds.center(),
                        delta: ScrollDelta::Lines(point(0., y)),
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            })
        });
        cx.run_until_parked();
    };

    for y in [3., -3.] {
        shell.update(cx, |shell, _| {
            shell.panes[0]
                .as_mut()
                .unwrap()
                .pane
                .scroll_to(if y > 0. { 0. } else { f32::MAX });
        });
        draw(cx);
        spin(cx, y);
        changes.set(0);
        for _ in 0..8 {
            spin(cx, y);
        }
        assert_eq!(changes.get(), 0);
    }
    close(&shell, cx);
}

#[gpui::test]
fn an_explicit_reload_starts_during_the_cursor_watch_lease(cx: &mut TestAppContext) {
    let (shell, cx, _lines, _) = hundred_k(cx);
    draw(cx);
    let before = lists(&shell, cx);
    receive(
        &shell,
        cx,
        BackendEvent::Changed {
            path: "/files".into(),
        },
    );
    key(cx, "down");
    assert_eq!(lists(&shell, cx), before);
    key(cx, "f5");
    assert_eq!(lists(&shell, cx), before + 1);
    close(&shell, cx);
}

#[gpui::test]
fn open_after_a_queued_cursor_move_uses_the_new_listing(cx: &mut TestAppContext) {
    let (shell, cx, mut lines, _all) = hundred_k(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell
                .step(0, Step::Open("/other".into()), window, cx)
                .unwrap();
        });
    });
    let commands: Vec<_> = sent(&mut lines)
        .iter()
        .filter_map(|line| flea::json::field_str(line, "c"))
        .collect();
    assert!(commands.windows(2).any(|pair| pair == ["list", "fsinfo"]));
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.pane(0).unwrap().place().to_owned()),
        "/other"
    );
    land_on(
        &shell,
        cx,
        0,
        "/other",
        vec![row("first", true), row("second", true)],
        2,
        2,
    );
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.pane(0).unwrap().place().to_owned()),
        "/other/second"
    );
    close(&shell, cx);
}

#[gpui::test]
fn transient_owners_cancel_a_queued_open_before_listing_lands(cx: &mut TestAppContext) {
    use crate::tabs::state::{pack, Tab};
    for replacement in ["escape", "blur", "pane", "settings", "tab"] {
        let (shell, cx, mut lines, _all) = hundred_k(cx);
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let path = if replacement == "tab" {
                    "/files"
                } else {
                    "/other"
                };
                if replacement == "tab" {
                    let mut other = Tab::at(path);
                    other.cursor = 1;
                    other.identity = 2;
                    let mut first = Tab::at(path);
                    first.identity = 1;
                    shell.strip.tabs[0].tabs = Some(pack(vec![first, other], 0, None));
                    shell.with_tabs(|_, _| {});
                }
                shell.step(0, Step::Open(path.into()), window, cx).unwrap();
            });
        });
        key(cx, "enter");
        shell.read_with(cx, |shell, _| {
            assert!(
                shell.panes[0].as_ref().unwrap().input.has_queued(),
                "{replacement}"
            );
        });
        match replacement {
            "escape" => key(cx, "escape"),
            "blur" => {
                cx.deactivate_window();
                cx.run_until_parked();
                cx.update(|window, _| window.activate_window());
            }
            "settings" => {
                cx.update(|window, cx| {
                    shell.update(cx, |shell, cx| shell.open_settings(window, cx))
                });
                key(cx, "escape");
                assert!(!shell.read_with(cx, |shell, _| shell.settings.opened));
            }
            _ => cx.update(|window, cx| {
                shell.update(cx, |shell, cx| match replacement {
                    "pane" => {
                        shell.set_focus_side(1);
                        shell.set_focus_side(0);
                    }
                    "tab" => assert!(shell.tab_action("tabNext", window, cx)),
                    _ => unreachable!(),
                })
            }),
        }
        shell.read_with(cx, |shell, _| {
            assert!(
                !shell.panes[0].as_ref().unwrap().input.has_queued(),
                "{replacement}"
            );
        });
        sent(&mut lines);
        let path = if replacement == "tab" {
            "/files"
        } else {
            "/other"
        };
        land_on(
            &shell,
            cx,
            0,
            path,
            vec![row("first", true), row("second", true)],
            2,
            2,
        );
        assert!(
            !sent(&mut lines).iter().any(|line| {
                matches!(
                    flea::json::field_str(line, "c").as_deref(),
                    Some("open" | "list")
                )
            }),
            "{replacement}"
        );
        close(&shell, cx);
    }
}
