use super::*;

#[gpui::test]
fn u25_later_navigation_supersedes_the_saved_tab_cursor(cx: &mut TestAppContext) {
    let (backend, mut requests) = Backend::test_lines();
    let mut cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let entity = cx.new(|cx| shell_with(backend, cx));
        entity.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            std::rc::Rc::get_mut(&mut host.pane.held).unwrap().rows[200].name = "target.txt".into();
            host.pane.cursor = 200;
            shell.open_tab(0, "/other".into(), window, cx);
            land(shell, "/other", &[("one", false)], 3, window, cx);
            key(shell, "ctrl-pageup", window, cx);
            assert!(
                std::iter::from_fn(&mut requests)
                    .any(|line| line.contains("\"select\":\"/files/target.txt\"")),
                "the initial window request carries the saved name"
            );
            assert_eq!(
                shell.step(
                    0,
                    crate::window::navigate::Step::Open("/superseding".into()),
                    window,
                    cx
                ),
                Ok(true)
            );
            land(
                shell,
                "/superseding",
                &[("one", false), ("two", false)],
                4,
                window,
                cx,
            );
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 0);
            assert_eq!(
                shell.strip.tabs[0].tabs.as_ref().unwrap().pending,
                Default::default()
            );
        });
    });
}

#[gpui::test]
fn u25_native_drop_zone_tracks_the_drawn_strip_and_full_capacity_own_return(
    cx: &mut TestAppContext,
) {
    use gpui::{point, px};
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell
                .strip
                .drop_zone
                .get()
                .unwrap()
                .contains(&point(px(40.), px(120.))));
            for _ in 1..9 {
                key(shell, "t", window, cx);
            }
        })
    });
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert_eq!(shell.strip.drop_zone.get(), shell.strip.bounds.get());
            assert!(!shell
                .strip
                .drop_zone
                .get()
                .unwrap()
                .contains(&point(px(40.), px(120.))));
            assert!(!shell.strip.capacity.get());
            let now = shell.tab_now();
            shell.with_tabs(|bar, panes| bar.tab_lift_began(panes, 0, now));
            assert!(shell.tab_native_payload(cx).is_some());
            assert!(
                shell.strip.capacity.get(),
                "own native return requires no free slot"
            );
            let payload = shell.strip.bar.out_payload.clone();
            assert!(shell.with_tabs(|bar, panes| bar.strip_drop(panes, &payload, 0., now)));
            shell.strip.bar.out_finished(now);
            assert_eq!(shell.strip.tabs[0].count(), 9);
            // WindowBody.qml: Dual never takes a window-wide drop; its drawn strip keeps its own DropArea.
            shell.view = crate::window::startup::View::Dual;
            shell.sync_tabs(window, cx);
            assert_eq!(shell.strip.drop_zone.get(), shell.strip.bounds.get());
            assert!(!shell
                .strip
                .drop_zone
                .get()
                .unwrap()
                .contains(&point(px(40.), px(120.))));
        })
    });
}

// EY-469: Enter below a strip must admit the tab so a later strip drop can land.
#[gpui::test]
fn ey469_a_tab_entering_below_a_shown_strip_drops_on_it(cx: &mut TestAppContext) {
    use super::super::transfer;
    use crate::g2::drag_drop::router::{self, Native, Offered};
    use gpui::{point, px};
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|_, cx| shell_with(backend, cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.follow_tab_drags(window, cx);
            key(shell, "t", window, cx);
        })
    });
    cx.run_until_parked_with_frame();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let tabs = shell.geometry(window).tabs;
            let right = f32::from(window.viewport_size().width) * 0.97;
            let strip = (right, tabs.y + tabs.height / 2.);
            let below = (right, tabs.y + tabs.height + 200.);
            let zone = shell.strip.drop_zone.get().unwrap();
            assert!(zone.contains(&point(px(strip.0), px(strip.1))));
            assert!(!zone.contains(&point(px(below.0), px(below.1))));
            let id = window.window_handle().window_id().as_u64();
            let shared = router::shared(cx);
            let types = [transfer::TAB_MIME.to_string()];
            let entered = shared.offer(&Offered {
                window: id,
                position: below,
                types: &types,
            });
            assert!(entered.move_, "the Enter below the strip takes the tab");
            let payload = transfer::payload("222", "lift-9", "/files/child", "list", "");
            let data = |mime: &str| {
                (mime == transfer::TAB_MIME).then(|| std::sync::Arc::from(payload.as_bytes()))
            };
            let at = |position, dropped| {
                Native::new(id, position, dropped, &types, &data, None, false, false)
            };
            assert!(shared.land(&at(below, false)), "the Enter is admitted");
            assert!(
                !shared.land(&at(below, true)),
                "a drop off the strip is refused"
            );
            assert!(shared.land(&at(strip, true)), "a drop on the strip lands");
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let pending = shell
            .read(cx)
            .strip
            .bar
            .pending
            .as_ref()
            .map(|p| (p.token.clone(), p.at));
        assert_eq!(pending, Some(("lift-9".to_string(), Some(2))));
    });
}
