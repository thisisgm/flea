use super::*;
use crate::{
    g2::device_rail::process::{Event as ChildEvent, Handle, Job, KillProbe, Outcome, Runner},
    window::rail::OpenClaim,
};
use flea::jsondoc;
use gpui::{point, px, MouseButton, MouseDownEvent, PlatformInput};
use std::{cell::RefCell, rc::Rc, time::Duration};

const BLOCKS: &str = r#"{"blockdevices":[
{"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":1000000000,"children":[{"name":"nvme0n1p1","path":"/dev/nvme0n1p1","type":"part","mountpoints":["/"],"fstype":"ext4"}]},
{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"Backup","mountpoints":[null],"fstype":"ext4","size":2000000}
]}"#;

type RecordedJob = (Vec<String>, async_channel::Sender<ChildEvent>, KillProbe);

#[derive(Default)]
struct FakeDevices {
    jobs: RefCell<Vec<RecordedJob>>,
}

impl Runner for FakeDevices {
    fn start(&self, job: Job) -> Handle {
        let (handle, sender, probe) = Handle::probed();
        self.jobs.borrow_mut().push((job.argv, sender, probe));
        handle
    }
}

impl FakeDevices {
    fn answer(&self, program: &str, occurrence: usize, body: &str) {
        let jobs = self.jobs.borrow();
        let (_, sender, _) = jobs
            .iter()
            .filter(|(argv, _, _)| argv[0] == program)
            .nth(occurrence)
            .unwrap_or_else(|| {
                let seen: Vec<_> = jobs.iter().map(|(argv, _, _)| argv.clone()).collect();
                panic!("missing {program} #{occurrence} in {seen:?}");
            });
        sender
            .try_send(ChildEvent::Exited(Outcome {
                code: 0,
                stdout: body.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.platform_window().force_frame();
    cx.run_until_parked_with_frame();
}

#[gpui::test]
fn loop4_r18_rail_undo_revokes_pending_device_mount_focus_claim(cx: &mut TestAppContext) {
    let mounted = BLOCKS.replace(
        r#""label":"Backup","mountpoints":[null]"#,
        r#""label":"Backup","mountpoints":["/run/media/gm/Backup"]"#,
    );
    assert_ne!(mounted, BLOCKS);
    for run_undo in [true, false] {
        let service = Rc::new(FakeDevices::default());
        let runner = service.clone();
        cx.update(|cx| {
            cx.set_global(crate::g2::device_rail::source::fixture::Services {
                runner,
                hostname: "minipc\n".into(),
                watch_wakes: None,
            });
        });
        let (shell, mut vcx) = open_root(cx, "default");
        vcx.update(|window, _| window.activate_window());
        land(&shell, &mut vcx, "/files", vec![row("alpha", true)], 1);
        service.answer("lsblk", 0, BLOCKS);
        service.answer("gio", 0, "");
        frame(&mut vcx);

        let places = shell.read_with(&vcx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
        let backup_index = places.read_with(&vcx, |producer, _| {
            producer
                .laid
                .borrow()
                .rows
                .iter()
                .find(|row| row.label == "Backup")
                .expect("Backup row painted in rail")
                .index
        });

        shell.update_in(&mut vcx, |shell, window, cx| {
            window.focus(&shell.dual_focus.rail, cx);
            shell.keyboard.context = flea::keys::Context::Rail;
        });
        places.update(&mut vcx, |producer, cx| {
            producer.set_cursor(backup_index, cx)
        });
        frame(&mut vcx);

        vcx.simulate_keystrokes("enter");
        frame(&mut vcx);

        assert_eq!(
            shell.read_with(&vcx, |shell, _| shell.rail.as_ref().unwrap().focus_on_open),
            Some(OpenClaim::Device),
            "Return on unmounted device must arm focus_on_open"
        );
        shell.update_in(&mut vcx, |shell, window, cx| {
            assert!(
                shell.dual_focus.rail.contains_focused(window, cx),
                "sidebar retains focus while mount runs"
            );
        });

        let _ = sent();
        if run_undo {
            vcx.simulate_keystrokes("ctrl-z");
            frame(&mut vcx);
            assert!(
                sent().iter().any(|line| line.contains(r#""c":"undo""#)),
                "Ctrl+Z from sidebar must route undo"
            );
        }

        // Complete gio mount -d /dev/sdb1 and the follow-up lsblk poll showing the mounted path.
        let _ = sent();
        service.answer("gio", 1, "");
        frame(&mut vcx);
        service.answer("lsblk", 1, &mounted);
        frame(&mut vcx);

        assert!(
            sent()
                .iter()
                .any(|line| line.contains("/run/media/gm/Backup")),
            "completed mount still opens its path (run_undo={run_undo})"
        );
        shell.update_in(&mut vcx, |shell, window, cx| {
            let rail_focused = shell.dual_focus.rail.contains_focused(window, cx);
            let list_focused = shell.focus.is_focused(window);
            if run_undo {
                assert!(
                    rail_focused && !list_focused,
                    "mount completion after Ctrl+Z must keep focus in sidebar"
                );
                assert_eq!(shell.keyboard.context, flea::keys::Context::Rail);
            } else {
                assert!(
                    !rail_focused && list_focused,
                    "control mount completion without Ctrl+Z hands focus to listing"
                );
                assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
            }
        });
    }
}

#[gpui::test]
fn loop4_r18_rail_pane_shortcut_clears_pending_focus_handoff(cx: &mut TestAppContext) {
    let (shell, mut vcx) = ready(cx, "default");
    vcx.update(|window, _| window.activate_window());
    shell.update_in(&mut vcx, |shell, window, cx| {
        let mut state = shell.launch.settings.data.clone();
        crate::g2::settings_pages::seams::merge(
            &mut state,
            &jsondoc::parse(r#"{"places":{"autoHide":true,"sidebarWidth":192}}"#).unwrap(),
        );
        shell.apply_settings(state, window, cx);
    });
    frame(&mut vcx);

    vcx.simulate_mouse_move(point(px(1.), px(100.)), None, Modifiers::none());
    vcx.run_until_parked();
    vcx.advance_clock(Duration::from_millis(crate::rail::DWELL_MS));
    let mut cover = None;
    for _ in 0..8 {
        frame(&mut vcx);
        cover = shell.read_with(&vcx, |shell, cx| {
            shell
                .rail
                .as_ref()
                .and_then(|join| join.host.read(cx).cover())
        });
        if cover.is_some() {
            break;
        }
    }
    assert!(cover.is_some(), "overlay rail must paint before mouse-down");
    let hit = shell.update_in(&mut vcx, |shell, window, _| {
        let rail = shell.geometry(window).rail;
        point(px(rail.x + 40.), px(rail.y + 40.))
    });
    vcx.simulate_mouse_move(hit, None, Modifiers::none());
    frame(&mut vcx);

    shell.update_in(&mut vcx, |shell, window, cx| {
        assert!(shell.focus.is_focused(window));
        assert!(!shell.dual_focus.rail.contains_focused(window, cx));
        let host = shell.rail.as_ref().unwrap().host.read(cx);
        assert!(host.rail.drawn(), "overlay rail must stay drawn at {hit:?}");
    });

    // Dispatch MouseDown without drawing a frame so focus_pending is still armed when / arrives.
    vcx.platform_window()
        .simulate_input(PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: hit,
            click_count: 1,
            ..MouseDownEvent::default()
        }));

    shell.update_in(&mut vcx, |shell, window, cx| {
        let pending = shell.rail.as_ref().unwrap().focus_pending;
        let rail_focused = shell.dual_focus.rail.contains_focused(window, cx);
        let drawn = shell.rail.as_ref().unwrap().host.read(cx).rail.drawn();
        let mode = shell.rail.as_ref().unwrap().host.read(cx).rail.mode();
        assert_eq!(
            pending,
            Some(true),
            "sidebar mouse-down must arm focus_pending before the next frame (rail_focused={rail_focused}, drawn={drawn}, mode={mode:?}, hit={hit:?})"
        );
        let slash = press("/", Some("/"), Some("/"), Modifiers::none(), false);
        shell.key(&slash, window, cx);
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.filter.owner.typing(), "/ must open Filter immediately");
        assert!(shell.focus.is_focused(window));
    });

    // Next render runs route_rail; sidebar must not steal focus back from Filter.
    frame(&mut vcx);
    shell.update_in(&mut vcx, |shell, window, cx| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(
            host.filter.owner.typing(),
            "Filter must stay open after render"
        );
        assert!(
            shell.focus.is_focused(window),
            "Filter must keep keyboard focus after route_rail"
        );
        assert!(
            !shell.dual_focus.rail.contains_focused(window, cx),
            "route_rail must not steal focus back to sidebar"
        );
        assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
    });

    vcx.simulate_keystrokes("n");
    assert_eq!(
        shell.read_with(&vcx, |shell, _| {
            shell.panes[0]
                .as_ref()
                .unwrap()
                .filter
                .owner
                .query()
                .to_owned()
        }),
        "n"
    );
}

#[gpui::test]
fn loop4_r19_dual_pane_focus_key_clears_pending_rail_focus_handoff(cx: &mut TestAppContext) {
    for (start_side, key, want_side) in [(0usize, "right", 1usize), (1usize, "left", 0usize)] {
        let (shell, mut vcx) = crate::window::dispatch::test_shell::open_root_with(
            cx,
            r#""keys":"commander","view":"dual""#,
            None,
        );
        vcx.update(|window, _| window.activate_window());
        land(&shell, &mut vcx, "/files", vec![row("alpha", true)], 1);
        crate::window::dispatch::test_shell::land_on(
            &shell,
            &mut vcx,
            1,
            "/files",
            vec![row("beta", true)],
            1,
            1,
        );
        shell.update_in(&mut vcx, |shell, window, cx| {
            let mut state = shell.launch.settings.data.clone();
            crate::g2::settings_pages::seams::merge(
                &mut state,
                &jsondoc::parse(r#"{"places":{"autoHide":true,"sidebarWidth":192}}"#).unwrap(),
            );
            shell.apply_settings(state, window, cx);
            shell.focus_pane(start_side, cx);
            window.focus(&shell.focus, cx);
        });
        frame(&mut vcx);

        vcx.simulate_mouse_move(point(px(1.), px(100.)), None, Modifiers::none());
        vcx.run_until_parked();
        vcx.advance_clock(Duration::from_millis(crate::rail::DWELL_MS));
        let mut cover = None;
        for _ in 0..8 {
            frame(&mut vcx);
            cover = shell.read_with(&vcx, |shell, cx| {
                shell
                    .rail
                    .as_ref()
                    .and_then(|join| join.host.read(cx).cover())
            });
            if cover.is_some() {
                break;
            }
        }
        assert!(cover.is_some(), "overlay rail must paint before mouse-down");
        let hit = shell.update_in(&mut vcx, |shell, window, _| {
            let rail = shell.geometry(window).rail;
            point(px(rail.x + 40.), px(rail.y + 40.))
        });
        vcx.simulate_mouse_move(hit, None, Modifiers::none());
        frame(&mut vcx);

        shell.update_in(&mut vcx, |shell, window, cx| {
            assert_eq!(shell.view, View::Dual);
            assert_eq!(shell.focus_side, start_side);
            assert!(shell.focus.is_focused(window));
            assert!(!shell.dual_focus.rail.contains_focused(window, cx));
            assert!(shell.rail.as_ref().unwrap().host.read(cx).rail.drawn());
        });

        // Dispatch MouseDown without drawing a frame so focus_pending is still armed when Alt+Left/Right arrives.
        vcx.platform_window()
            .simulate_input(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: hit,
                click_count: 1,
                ..MouseDownEvent::default()
            }));

        shell.update_in(&mut vcx, |shell, window, cx| {
            assert_eq!(
                shell.rail.as_ref().unwrap().focus_pending,
                Some(true),
                "sidebar mouse-down must arm focus_pending before the next frame"
            );
            let event = press(key, None, None, Modifiers::alt(), false);
            shell.key(&event, window, cx);
            assert_eq!(shell.focus_side, want_side);
            assert!(shell.focus.is_focused(window));
        });

        // Next render runs route_rail; sidebar must not steal focus back from the target Dual pane.
        frame(&mut vcx);
        shell.update_in(&mut vcx, |shell, window, cx| {
            assert_eq!(
                shell.focus_side, want_side,
                "target Dual pane must stay active"
            );
            assert!(
                shell.focus.is_focused(window),
                "target Dual pane must keep keyboard focus after route_rail"
            );
            assert!(
                !shell.dual_focus.rail.contains_focused(window, cx),
                "route_rail must not steal focus back to sidebar"
            );
            assert_eq!(shell.keyboard.context, flea::keys::Context::Listing);
        });
    }
}
