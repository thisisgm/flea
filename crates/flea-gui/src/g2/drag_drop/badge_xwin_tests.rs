//! Two-window regression tests for the drag indicator badge (#453).
use super::*;
use crate::g2::drag_drop::mounted_tests::{centre, frame, open, Root};
use crate::g2::drag_drop::router::{self, Native};
use crate::list::bench;
use gpui::{
    point, px, size, AppContext, ExternalDragPayload, ExternalPaths, FileDropEvent, InputEvent,
    Modifiers, MouseButton, MouseExitEvent, Pixels, PlatformInput, Point, TestAppContext,
    VisualTestContext, WindowHandle,
};

struct XwinRig {
    root: Root,
    cx: TestAppContext,
    a: WindowHandle<Shell>,
    b: WindowHandle<Shell>,
    avcx: VisualTestContext,
    bvcx: VisualTestContext,
    a_folder: Point<Pixels>,
    b_folder: Point<Pixels>,
    b_file: Point<Pixels>,
    edge: Point<Pixels>,
    paths: ExternalPaths,
}

impl XwinRig {
    fn start(tag: &str) -> Self {
        let root = Root::new(tag);
        let other = format!("{}/alpha", root.src());
        std::fs::create_dir_all(format!("{other}/alpha")).unwrap();
        std::fs::write(format!("{other}/plain.txt"), b"x").unwrap();
        let mut cx = bench::real_cx();
        let (a, _) = open(&mut cx, root.src());
        let (b, _) = open(&mut cx, other);
        for h in [a, b] {
            h.update(&mut cx, |s, w, cx| s.follow_file_drags(w, cx))
                .unwrap();
            frame(&mut cx, h);
        }
        let (a_folder, file) = (centre(&mut cx, a, 0), centre(&mut cx, a, 1));
        let (b_folder, b_file) = (centre(&mut cx, b, 0), centre(&mut cx, b, 1));
        let edge = point(px(1095.), file.y + px(200.));
        let paths = ExternalPaths(vec![format!("{}/b.txt", root.src()).into()].into());
        cx.platform()
            .window(a.into())
            .unwrap()
            .set_start_external_drag_result(true);
        let mut avcx = VisualTestContext::from_window(a.into(), &cx);
        let bvcx = VisualTestContext::from_window(b.into(), &cx);
        avcx.simulate_mouse_move(file, None, Modifiers::none());
        avcx.simulate_mouse_down(file, MouseButton::Left, Modifiers::none());
        avcx.simulate_mouse_move(
            point(file.x + px(35.), file.y),
            Some(MouseButton::Left),
            Modifiers::none(),
        );
        avcx.run_until_parked();
        Self {
            root,
            cx,
            a,
            b,
            avcx,
            bvcx,
            a_folder,
            b_folder,
            b_file,
            edge,
            paths,
        }
    }

    fn assert_a(&mut self, verb: Option<Verb>, quads: usize) {
        assert_win(&mut self.avcx, self.a, verb, quads);
    }

    fn assert_b(&mut self, verb: Option<Verb>, quads: usize) {
        assert_win(&mut self.bvcx, self.b, verb, quads);
    }

    fn b_drop_target(&mut self) -> Option<usize> {
        self.b
            .update(&mut self.bvcx, |s, w, cx| {
                s.list_states(0, w, cx).drop_target
            })
            .unwrap()
    }

    fn notify_a(&mut self) {
        let _ = self.a.update(&mut self.avcx, |_, _, cx| cx.notify());
        self.avcx.run_until_parked();
    }

    fn set_a_mods(&mut self, control: bool, shift: bool) {
        self.avcx.simulate_modifiers_change(Modifiers {
            control,
            shift,
            ..Modifiers::none()
        });
        self.cx.run_until_parked();
    }

    fn cross_a_to(&mut self, dest: WindowHandle<Shell>, pos: Point<Pixels>, mouse_exit: bool) {
        let payloads = self
            .cx
            .platform()
            .window(self.a.into())
            .unwrap()
            .external_drag_payloads();
        let ExternalDragPayload::Mime(payload) = &payloads[0] else {
            panic!("expected native drag payload");
        };
        let types: Vec<_> = payload
            .data
            .representations()
            .iter()
            .map(|e| e.mime_type().to_owned())
            .collect();
        let get = |mime: &str| payload.data.get(mime);
        let (a, edge, paths) = (self.a, self.edge, self.paths.clone());
        self.cx.update(|cx| {
            cx.update_window(a.into(), |_, w, cx| {
                if mouse_exit {
                    w.dispatch_event(
                        PlatformInput::MouseExited(MouseExitEvent {
                            position: edge,
                            pressed_button: None,
                            modifiers: Modifiers::none(),
                        }),
                        cx,
                    );
                }
                w.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
            })
            .unwrap();
            cx.update_window(dest.into(), |_, w, cx| {
                // The platform reads the offer at every entry.
                assert!(router::shared(cx).land(&Native::new(
                    w.window_handle().window_id().as_u64(),
                    (f32::from(pos.x), f32::from(pos.y)),
                    false,
                    &types,
                    &get,
                    Some(gpui::NativeDragAction::Copy),
                    false,
                    false,
                )));
                enter_drop(
                    w,
                    pos,
                    FileDropEvent::Entered {
                        position: pos,
                        paths,
                    },
                    cx,
                );
            })
            .unwrap();
        });
        self.cx.run_until_parked();
    }

    fn return_b_to_a(&mut self, a_pos: Point<Pixels>, batched: bool) {
        let (a, b, paths) = (self.a, self.b, self.paths.clone());
        let enter = FileDropEvent::OwnDragEntered {
            position: a_pos,
            paths,
        };
        if batched {
            self.cx.update(|cx| {
                cx.update_window(b.into(), |_, w, cx| {
                    w.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
                })
                .unwrap();
                cx.update_window(a.into(), |_, w, cx| enter_drop(w, a_pos, enter, cx))
                    .unwrap();
            });
        } else {
            self.bvcx
                .update(|w, cx| w.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx));
            self.avcx.update(|w, cx| enter_drop(w, a_pos, enter, cx));
        }
        self.cx.run_until_parked();
    }
}

fn assert_win(
    vcx: &mut VisualTestContext,
    handle: WindowHandle<Shell>,
    verb: Option<Verb>,
    quads: usize,
) {
    vcx.run_until_parked_with_frame();
    assert_eq!(
        handle
            .update(vcx, |s, w, cx| s.file_drag_verb(w, cx))
            .unwrap(),
        verb
    );
    assert_eq!(painted_badges(vcx), quads);
}

fn pending(vcx: &mut VisualTestContext, position: Point<Pixels>) {
    vcx.update(|w, cx| {
        w.dispatch_event(FileDropEvent::Pending { position }.to_platform_input(), cx)
    });
}

fn enter_drop(window: &mut Window, position: Point<Pixels>, enter: FileDropEvent, cx: &mut App) {
    for ev in [enter, FileDropEvent::Pending { position }] {
        window.dispatch_event(ev.to_platform_input(), cx);
    }
}

fn painted_badges(vcx: &mut VisualTestContext) -> usize {
    vcx.update(|window, cx| {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let colors = BadgeColors::resolve(theme, Verb::Move);
        let scale = window.scale_factor();
        window
            .painted_quads()
            .iter()
            .filter(|q| {
                q.border_widths.top.0 > 0.
                    && q.border_color == colors.border
                    && q.background == colors.ground.into()
                    && q.bounds.size.height.0 < 40. * scale
                    && q.bounds.size.width.0 > 30. * scale
            })
            .count()
    })
}

fn has_status(vcx: &mut VisualTestContext, handle: WindowHandle<Shell>, prefix: &str) -> bool {
    handle
        .update(vcx, |shell, _, cx| {
            shell.status_messages(cx, |m, _| {
                m.activities().iter().any(|e| e.text.starts_with(prefix))
            })
        })
        .unwrap()
}

fn open_empty_window(
    cx: &mut TestAppContext,
    dir: String,
) -> (WindowHandle<Shell>, VisualTestContext, Point<Pixels>) {
    use crate::{backend::Backend, list::pane::Held, pane::states::Kind, state::tests::shell_with};
    use std::rc::Rc;

    std::fs::create_dir_all(&dir).unwrap();
    let (backend, _) = Backend::test_operation_channel();
    let win = cx.open_window(size(px(1100.), px(700.)), move |_, cx| {
        let mut shell = shell_with(backend, cx);
        let host = shell.panes[0].as_mut().unwrap();
        host.path = dir;
        host.pane.held = Rc::new(Held {
            listing: 3,
            total: 0,
            start: 0,
            rows: vec![],
        });
        host.pane.state.kind = Kind::Empty;
        host.list.borrow_mut().typeface = bench::bench_typeface();
        shell
    });
    win.update(cx, |s, w, cx| s.follow_file_drags(w, cx))
        .unwrap();
    frame(cx, win);
    let mut vcx = VisualTestContext::from_window(win.into(), cx);
    let floor = win
        .update(&mut vcx, |shell, _, _| {
            let host = shell.panes[0].as_ref().unwrap();
            assert!(host.input.frame.is_none());
            let bounds = host.list.borrow().drawn.bounds;
            point(bounds.left() + px(80.), bounds.bottom() - px(20.))
        })
        .unwrap();
    (win, vcx, floor)
}

#[test]
fn source_window_paints_no_stray_badge_while_dragging_over_another_window() {
    let mut rig = XwinRig::start("badge-xwin");
    let edge = rig.edge;
    pending(&mut rig.avcx, edge);
    rig.avcx.run_until_parked();
    rig.assert_a(Some(Verb::Move), 1);

    // Leave A and enter B in one batch before A's next frame.
    rig.cross_a_to(rig.b, rig.b_folder, true);
    rig.assert_a(None, 0);
    rig.assert_b(Some(Verb::Move), 1);

    // Pressing Ctrl and repainting A keeps A's held status line without painting a stray badge.
    rig.set_a_mods(true, false);
    rig.notify_a();
    rig.assert_a(None, 0);
    assert!(has_status(&mut rig.avcx, rig.a, "Copy 1 item to a folder"));
    rig.assert_b(Some(Verb::Copy), 1);

    // Returning to A clears B's badge and restores A's badge.
    rig.return_b_to_a(edge, false);
    rig.assert_a(Some(Verb::Copy), 1);
    rig.assert_b(None, 0);

    // Second leave (FileDropEvent::Exited without MouseExited) still suppresses A's badge.
    rig.cross_a_to(rig.b, rig.b_folder, false);
    rig.assert_a(None, 0);
}

#[test]
fn second_leave_from_folder_cue_to_blank_ground_paints_no_stray_badge() {
    let mut rig = XwinRig::start("badge-xwin-folder");
    rig.cross_a_to(rig.b, rig.b_folder, true);
    assert_eq!(painted_badges(&mut rig.avcx), 0);

    // Return to A onto a folder row so A holds a live folder cue with loaded facts.
    rig.return_b_to_a(rig.a_folder, false);
    rig.avcx.run_until_parked_with_frame();
    assert!(
        rig.a
            .update(&mut rig.avcx, |s, w, cx| s.file_cue(w, cx).is_some())
            .unwrap(),
        "returning to a folder row on A must arm A's folder cue"
    );
    assert_eq!(painted_badges(&mut rig.avcx), 1);

    // Leave A a second time (no MouseExited) and enter blank ground in B before A's next frame.
    let b_blank = point(px(1095.), rig.b_folder.y + px(200.));
    rig.cross_a_to(rig.b, b_blank, false);
    rig.assert_a(None, 0);
    rig.assert_b(Some(Verb::Move), 1);

    // Repaint, Ctrl modifier change, and further movement in B must all leave zero badge on A.
    rig.notify_a();
    assert_eq!(painted_badges(&mut rig.avcx), 0);

    rig.set_a_mods(true, false);
    rig.notify_a();
    rig.assert_a(None, 0);
    rig.assert_b(Some(Verb::Copy), 1);

    pending(
        &mut rig.bvcx,
        point(b_blank.x - px(24.), b_blank.y + px(12.)),
    );
    rig.cx.run_until_parked();
    rig.notify_a();
    rig.assert_a(None, 0);
}

#[test]
fn incoming_drag_over_blank_space_ordinary_file_and_empty_folder_paints_destination_badge() {
    let mut rig = XwinRig::start("badge-xwin-floor");
    let b_blank = point(px(1095.), rig.b_folder.y + px(200.));
    let (b_file, edge) = (rig.b_file, rig.edge);

    // Blank space in B resolves against B's pane folder without lighting any row or painting on A.
    rig.cross_a_to(rig.b, b_blank, true);
    rig.assert_a(None, 0);
    rig.assert_b(Some(Verb::Move), 1);
    assert_eq!(rig.b_drop_target(), None);

    // Source Ctrl and Ctrl+Shift update B's blank-space badge live while A stays clear.
    for (control, shift, want) in [(true, false, Verb::Copy), (true, true, Verb::Link)] {
        rig.set_a_mods(control, shift);
        rig.assert_a(None, 0);
        rig.assert_b(Some(want), 1);
    }

    // Moving onto an ordinary file row in B keeps the pane-folder badge and leaves no row lit.
    rig.set_a_mods(false, false);
    pending(&mut rig.bvcx, b_file);
    rig.cx.run_until_parked();
    rig.assert_a(None, 0);
    rig.assert_b(Some(Verb::Move), 1);
    assert_eq!(rig.b_drop_target(), None);

    // Exiting B and returning to A in one batch clears B's floor badge and restores A's badge.
    rig.return_b_to_a(edge, true);
    rig.assert_b(None, 0);
    rig.assert_a(Some(Verb::Move), 1);

    // An empty destination folder (Kind::Empty List with no row input surface) also paints a badge.
    let empty_dir = format!("{}/../empty", rig.root.src());
    let (empty_win, mut evcx, floor) = open_empty_window(&mut rig.cx, empty_dir);
    rig.cross_a_to(empty_win, floor, true);
    rig.assert_a(None, 0);
    assert_win(&mut evcx, empty_win, Some(Verb::Move), 1);
    evcx.update(|w, cx| w.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx));
    rig.cx.run_until_parked();
    assert_win(&mut evcx, empty_win, None, 0);
}
