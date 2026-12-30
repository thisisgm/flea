//! What a wide drag must not do around its handover: land twice, turn a tap into a drop, outlive its release or keep a list it no longer needs.
use super::mounted_tests::{centre, drain, frame, transfer, Root};
use super::router::{self, Native};
use super::vf3_spring_cases::hit;
use super::vf3_wide_tests::{dual, point_on};
use super::wide_offer_tests::{
    all, answer, lift_from, lift_with_lines, moved, offers, parent, paths, travel, ALL, WIDE,
};
use crate::{backend::Event, list::bench, state::Shell, window::startup::View};
use gpui::{
    point, px, FileDropEvent, Modifiers, MouseButton, NativeDragPhase, Pixels, Point,
    VisualTestContext, WindowHandle,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

fn serial(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> Option<u64> {
    handle
        .update(vcx, |shell, window, cx| {
            shell.file_drag_lift(window, cx).map(|lift| lift.serial)
        })
        .unwrap()
}

fn source(vcx: &mut VisualTestContext, source_id: u64, phase: NativeDragPhase) {
    vcx.update(|_, cx| {
        router::shared(cx).source(&gpui::NativeDragEvent {
            source_id,
            action: None,
            phase,
        });
    });
    vcx.run_until_parked();
}

fn release(vcx: &mut VisualTestContext, to: Point<Pixels>, keys: Modifiers) {
    vcx.simulate_mouse_up(to, MouseButton::Left, keys);
    vcx.run_until_parked();
}

fn line(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> String {
    handle
        .update(vcx, |shell, _, cx| {
            shell.status_messages(cx, |messages, _| {
                let texts = messages.activities().iter();
                texts.map(|entry| entry.text.clone()).collect()
            })
        })
        .unwrap()
}

fn drops(sent: &[String]) -> Vec<&String> {
    let drop = |line: &&String| line.contains("collisions") || line.contains("transfer");
    sent.iter().filter(drop).collect()
}

// The platform still holds the finished drag: the other program reads its list, so only the drop has been reported, or nothing yet.
#[test]
fn a_click_while_another_program_still_reads_the_drop_moves_nothing() {
    for (dropped, pressed) in [(false, true), (true, false), (true, true)] {
        let root = Root::new("wide-guard-click");
        let mut cx = bench::real_cx();
        let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
        let to = parent(&mut cx, handle, &root, true);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        answer(&mut vcx, handle, Event::Paths(paths(&root)));
        assert_eq!(offers(&vcx, handle), all(WIDE), "handed to the platform");
        let lifted = serial(&mut vcx, handle).expect("a live lift");
        if dropped {
            source(&mut vcx, lifted, NativeDragPhase::Dropped);
        }
        if pressed {
            vcx.simulate_mouse_down(to, MouseButton::Left, Modifiers::default());
        }
        release(&mut vcx, to, Modifiers::default());
        let sent = drain(&mut lines);
        let case = format!("dropped {dropped}, pressed {pressed}");
        assert!(drops(&sent).is_empty(), "{case}: {:?}", drops(&sent));
        let cancelled = cx
            .platform()
            .window(handle.into())
            .unwrap()
            .cancelled_drags();
        assert_eq!(cancelled, 0, "{case}: the other program keeps its transfer");
    }
}

// A shaky click crosses GPUI's 2 px but not Flea's 10, onto the folder row above.
#[test]
fn a_tap_that_shook_during_the_handover_is_still_a_tap() {
    let root = Root::new("wide-guard-slop");
    let mut cx = bench::real_cx();
    let (handle, press, mut lines) = lift_from(&mut cx, &root, 1..WIDE, |cx, handle| {
        let mut top = centre(cx, handle, 1);
        handle
            .update(cx, |shell, _, _| {
                let input = &shell.panes[0].as_ref().unwrap().input;
                while input.hit(top - point(px(0.), px(1.))) == Some(1) {
                    top.y -= px(1.);
                }
                let shaken = top - point(px(0.), px(3.));
                assert_eq!(input.hit(shaken), Some(0), "over the folder");
                (top, shaken)
            })
            .unwrap()
    });
    let shaken = press - point(px(0.), px(3.));
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    let left = |vcx: &mut VisualTestContext| {
        handle
            .update(vcx, |shell, window, cx| {
                shell.file_drag_lift(window, cx).map(|lift| lift.left)
            })
            .unwrap()
    };
    assert_eq!(left(&mut vcx), Some(false), "under the slop");
    answer(&mut vcx, handle, Event::Paths(paths(&root)[1..].to_vec()));
    assert_eq!(offers(&vcx, handle), all(WIDE - 1), "the handover ran");
    assert_eq!(left(&mut vcx), Some(false), "the handover is no travel");
    drain(&mut lines);
    vcx.simulate_event(FileDropEvent::Entered {
        position: shaken,
        paths: gpui::ExternalPaths(Default::default()),
    });
    assert!(vcx.update(|_, cx| cx.has_active_drag()), "back over Flea");
    vcx.simulate_event(FileDropEvent::Submit { position: shaken });
    vcx.run_until_parked();
    let sent = drain(&mut lines);
    assert!(drops(&sent).is_empty(), "{:?}", drops(&sent));
}

// The hand shakes 3 px inside the pressed row while the names arrive: the release is still that row's click.
#[test]
fn a_shaky_click_on_a_wide_selection_selects_its_row() {
    let mut wrong = Vec::new();
    for view in [View::List, View::Columns] {
        for accepted in [true, false] {
            let case = format!("{view:?}, accepted {accepted}");
            let root = Root::new("wide-guard-shaky");
            let mut cx = bench::real_cx();
            let shake = point(px(3.), px(0.));
            let (handle, press, mut lines) = lift_from(&mut cx, &root, 0..WIDE, |cx, handle| {
                handle
                    .update(cx, |shell, window, cx| shell.set_view(view, window, cx))
                    .unwrap();
                // Columns slides its tracks into place, so points are read after the motion settles.
                for _ in 0..4 {
                    frame(cx, handle);
                    cx.advance_clock(Duration::from_millis(500));
                }
                cx.platform()
                    .window(handle.into())
                    .unwrap()
                    .set_start_external_drag_result(accepted);
                let row = hit(cx, handle, 1);
                (row, row + shake)
            });
            let selected = |vcx: &mut VisualTestContext| {
                handle
                    .read_with(vcx, |shell, _| {
                        assert_eq!(shell.view, view, "the view is mounted");
                        shell.panes[0].as_ref().unwrap().selected.to_vec()
                    })
                    .unwrap()
            };
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            answer(&mut vcx, handle, Event::Paths(paths(&root)));
            assert_eq!(offers(&vcx, handle), all(WIDE), "{case}: offered once");
            let held = vcx.update(|_, cx| cx.has_active_drag());
            assert_eq!(held, !accepted, "{case}");
            assert_eq!(selected(&mut vcx).len(), WIDE, "{case}: before the release");
            drain(&mut lines);
            release(&mut vcx, press + shake, Modifiers::default());
            let sent = drain(&mut lines);
            assert!(drops(&sent).is_empty(), "{case}: {:?}", drops(&sent));
            let left = selected(&mut vcx);
            if left != [1] {
                wrong.push(format!("{case}: {} rows stay selected", left.len()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_release_off_every_target_before_the_answer_ends_the_drag() {
    for name in ["toolbar", "status bar", "outside"] {
        let root = Root::new("wide-guard-off");
        let mut cx = bench::real_cx();
        let (handle, row, mut lines) = lift_with_lines(&mut cx, &root);
        let at = match name {
            "toolbar" => point(px(900.), px(12.)),
            "status bar" => point(row.x, px(692.)),
            _ => point(px(-20.), row.y),
        };
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        travel(&mut vcx, at);
        assert!(!line(&mut vcx, handle).is_empty(), "{name}: a held drag");
        release(&mut vcx, at, Modifiers::default());
        for when in ["before", "after"] {
            frame(&mut cx, handle);
            assert_eq!(serial(&mut vcx, handle), None, "{name}, {when} the answer");
            assert_eq!(line(&mut vcx, handle), "", "{name}, {when} the answer");
            if when == "before" {
                answer(&mut vcx, handle, Event::Paths(paths(&root)));
            }
        }
        assert_eq!(offers(&vcx, handle), vec![], "{name}");
        let sent = drain(&mut lines);
        assert!(drops(&sent).is_empty(), "{name}: {:?}", drops(&sent));
    }
}

#[test]
fn a_list_read_for_the_hover_goes_when_the_drag_leaves_or_ends() {
    let root = Root::new("wide-guard-hover");
    let mut cx = bench::real_cx();
    let (handle, row, _lines) = lift_with_lines(&mut cx, &root);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    let own = handle
        .update(&mut vcx, |shell, window, cx| {
            shell.file_drag_lift(window, cx).unwrap().marker.encode()
        })
        .unwrap();
    let hover = |vcx: &mut VisualTestContext, marker: &str| {
        let types = ALL.map(str::to_owned);
        let data = |mime: &str| {
            Some(std::sync::Arc::from(if mime == ALL[0] {
                marker.as_bytes()
            } else {
                b"file:///a/x\r\n"
            }))
        };
        vcx.update(|window, cx| {
            let key = window.window_handle().window_id().as_u64();
            let native = Native::new(key, (9., 9.), false, &types, &data, None, false, false);
            assert!(router::shared(cx).land(&native));
        });
    };
    let kept = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| {
            let key = window.window_handle().window_id().as_u64();
            super::join::hovered(key, cx)
        })
    };
    hover(&mut vcx, &own);
    assert!(!kept(&mut vcx), "a window's own lift is never copied");
    vcx.simulate_keystrokes("escape");
    release(&mut vcx, row, Modifiers::default());
    let matching = format!("{}#7\n0\nmove\n%2Fa\n1\n1\n0\n1", super::instance());
    let foreign = "other#1\n0\nmove\n%2Fa\n1\n1\n0\n1";
    type End<'a> = &'a dyn Fn(&mut VisualTestContext);
    let ends: [(&str, &str, bool, End); 4] = [
        ("exited", foreign, false, &|vcx| {
            vcx.simulate_event(FileDropEvent::Exited)
        }),
        ("cancelled", &matching, true, &|vcx| {
            source(vcx, 7, NativeDragPhase::Cancelled)
        }),
        ("finished", &matching, true, &|vcx| {
            source(vcx, 7, NativeDragPhase::Finished)
        }),
        ("escape", foreign, false, &|vcx| {
            handle
                .update(vcx, |shell, window, cx| shell.escape_file_drag(window, cx))
                .unwrap();
        }),
    ];
    for (name, marker, keeps_foreign, end) in ends {
        if keeps_foreign {
            hover(&mut vcx, foreign);
            assert!(kept(&mut vcx), "{name}: foreign hovering");
            end(&mut vcx);
            assert!(kept(&mut vcx), "{name}: unrelated foreign hover stays");
        }
        hover(&mut vcx, marker);
        assert!(kept(&mut vcx), "{name}: hovering");
        end(&mut vcx);
        assert!(!kept(&mut vcx), "{name}");
    }
}

#[test]
fn a_late_answer_for_one_pane_leaves_the_other_panes_drag_alone() {
    let (left, right) = (Root::new("wide-guard-a"), Root::new("wide-guard-b"));
    let mut cx = bench::real_cx();
    let (handle, _left, _right) = dual(&mut cx, &left, &right);
    let presses = [0, 1].map(|side| point_on(&mut cx, handle, side));
    let tries = Rc::new(Cell::new(0));
    let window = cx.platform().window(handle.into()).unwrap();
    window.set_start_external_drag_result(true);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    for (side, press) in presses.into_iter().enumerate() {
        vcx.simulate_mouse_move(press, None, Modifiers::default());
        vcx.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
        travel(&mut vcx, press + point(px(20.), px(0.)));
        if side == 0 {
            vcx.simulate_keystrokes("escape");
            release(&mut vcx, press, Modifiers::default());
        }
    }
    let waiting = serial(&mut vcx, handle);
    assert!(waiting.is_some(), "the right pane's drag waits");
    let asked = tries.clone();
    window.set_external_drag_ready_handler(move || {
        asked.set(asked.get() + 1);
        true
    });
    answer(&mut vcx, handle, Event::Paths(Vec::new()));
    assert_eq!(tries.get(), 0, "no handover for a drag still waiting");
    assert_eq!(serial(&mut vcx, handle), waiting);
    assert_eq!(offers(&vcx, handle), vec![]);
}

#[test]
fn a_refused_handover_keeps_the_pointer_and_tries_again_outside() {
    let root = Root::new("wide-guard-refused");
    let mut cx = bench::real_cx();
    let (handle, row, _lines) = lift_with_lines(&mut cx, &root);
    let window = cx.platform().window(handle.into()).unwrap();
    window.set_start_external_drag_result(false);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    answer(&mut vcx, handle, Event::Paths(paths(&root)));
    assert_eq!(offers(&vcx, handle).len(), 1, "refused once");
    let pointer = vcx.update(|window, cx| (window.mouse_position(), cx.has_active_drag()));
    assert_eq!(pointer, (row + point(px(12.), px(0.)), true));
    window.set_start_external_drag_result(true);
    travel(&mut vcx, point(px(-20.), row.y));
    let starts = offers(&vcx, handle);
    assert_eq!((starts.len(), &starts[1..]), (2, &all(WIDE)[..]));
    assert!(!vcx.update(|_, cx| cx.has_active_drag()), "handed over");
}

#[test]
fn a_backend_that_ended_leaves_no_drag_waiting_for_names() {
    let root = Root::new("wide-guard-ended");
    let mut cx = bench::real_cx();
    let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
    let to = parent(&mut cx, handle, &root, true);
    let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
    release(&mut vcx, to, Modifiers::default());
    let pending = |vcx: &mut VisualTestContext| {
        vcx.update(|window, cx| super::join::pending_drop(window, 0, cx))
    };
    assert!(pending(&mut vcx), "the drop waits for the names");
    answer(&mut vcx, handle, Event::Drained);
    assert!(!pending(&mut vcx));
    let names = paths(&root);
    let claimed = handle.update(&mut vcx, |shell, window, cx| {
        shell.drag_paths(0, &names, window, cx)
    });
    assert!(!claimed.unwrap(), "the next backend's names are not its");
    vcx.run_until_parked();
    let sent = drain(&mut lines);
    assert!(drops(&sent).is_empty(), "{:?}", drops(&sent));
}

#[test]
fn ctrl_at_a_release_around_the_handover_copies() {
    for raced in [false, true] {
        let root = Root::new("wide-guard-ctrl");
        let mut cx = bench::real_cx();
        let (handle, _, mut lines) = lift_with_lines(&mut cx, &root);
        let to = parent(&mut cx, handle, &root, true);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        let names = Event::Paths(paths(&root));
        if raced {
            answer(&mut vcx, handle, names);
            vcx.simulate_event(FileDropEvent::OwnDragEntered {
                position: to,
                paths: gpui::ExternalPaths(Default::default()),
            });
            vcx.simulate_modifiers_change(Modifiers::control());
            vcx.simulate_event(FileDropEvent::Submit { position: to });
        } else {
            release(&mut vcx, to, Modifiers::control());
            answer(&mut vcx, handle, names);
        }
        let sent = transfer(&mut vcx, handle, &mut lines);
        assert_eq!(moved(&sent, &root), WIDE, "raced {raced}");
        assert!(sent.contains(r#""op":"copy""#), "raced {raced}");
    }
}
