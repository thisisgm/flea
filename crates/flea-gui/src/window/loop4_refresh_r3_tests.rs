use super::*;

#[gpui::test]
fn loop4_r3_capture_targets_avoids_copying_oversized_selection_and_non_destructive_pairs(
    cx: &mut TestAppContext,
) {
    // 1. Oversized unfiltered and filtered selections must not allocate/copy marks on capture.
    let (shell, mut vcx) = ready(cx, "default");
    shell.update(&mut vcx, |shell, _| {
        shell.keyboard.capture_sequence_path("/files");
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = (0..100_000).collect();
        let host = shell.panes[0].as_ref().unwrap();
        let before = crate::list::bench::allocations();
        shell.keyboard.capture_sequence_row(host);
        let unfiltered_allocs = crate::list::bench::allocations() - before;
        assert_eq!(
            unfiltered_allocs, 0,
            "oversized unfiltered selection must reject before copying"
        );

        let host = shell.panes[0].as_mut().unwrap();
        host.filter.shown = Some(std::rc::Rc::from((0..50_000).collect::<Vec<_>>()));
        let host = shell.panes[0].as_ref().unwrap();
        let before = crate::list::bench::allocations();
        shell.keyboard.capture_sequence_row(host);
        let filtered_allocs = crate::list::bench::allocations() - before;
        assert_eq!(
            filtered_allocs, 0,
            "oversized filtered selection must reject without copying"
        );
    });

    // 2. Non-destructive Vim g must not capture target identities even when marks fit in held rows.
    let (shell, mut vcx) = ready(cx, "vim");
    shell.update(&mut vcx, |shell, _| {
        shell.keyboard.capture_sequence_path("/files");
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = vec![0, 1];
        let seat = shell.sequence_seat(shell.panes[0].as_ref().unwrap());
        let event = press("g", Some("g"), Some("g"), Modifiers::none(), false);
        let resolved =
            shell
                .keyboard
                .resolve_at("vim", &event, Modifiers::none(), false, seat, Some(100));
        assert_eq!(resolved, crate::window::input::Dispatch::Armed);
        let host = shell.panes[0].as_ref().unwrap();
        let before = crate::list::bench::allocations();
        shell.keyboard.capture_sequence_row(host);
        let vim_g_allocs = crate::list::bench::allocations() - before;
        assert_eq!(
            vim_g_allocs, 0,
            "non-destructive Vim g must not allocate target identities"
        );
    });

    // 3. Unchanged listing generation must not recapture targets on refresh_sequence_row.
    let (shell, mut vcx) = ready(cx, "default");
    shell.update(&mut vcx, |shell, _| {
        shell.keyboard.capture_sequence_path("/files");
        let host = shell.panes[0].as_mut().unwrap();
        *host.selected = vec![0, 1];
        let host = shell.panes[0].as_ref().unwrap();
        shell.keyboard.capture_sequence_row(host);
        let seat = shell.sequence_seat(host);
        let host = shell.panes[0].as_ref().unwrap();
        let before = crate::list::bench::allocations();
        let (same_scope, same_targets) = shell.keyboard.refresh_sequence_row(host, seat);
        let same_listing_allocs = crate::list::bench::allocations() - before;
        assert!(same_scope && same_targets);
        assert_eq!(
            same_listing_allocs, 0,
            "refresh_sequence_row must skip recapture when listing has not changed"
        );
    });

    // 4. Small marked set fitting in held rows keeps exact dd target-set proof across refresh.
    for replaced in [false, true] {
        let (shell, mut vcx) = ready(cx, "default");
        shell.update(&mut vcx, |shell, _| {
            let host = shell.panes[0].as_mut().unwrap();
            let clock = &mut host.pane.clock;
            clock.use_manual();
            clock.advance_manual(std::time::Duration::from_millis(100));
            *host.selected = vec![0, 1];
            host.input.selection.sync(&host.selected);
        });
        vcx.simulate_keystrokes("d");
        shell.update_in(&mut vcx, |shell, window, cx| {
            shell.transfer_refresh(0, window, cx)
        });
        let mut second = row("beta", true);
        if replaced {
            second.source = Some("1:9999:16384".into());
        }
        land(
            &shell,
            &mut vcx,
            "/files",
            vec![row("alpha", true), second, row("notes.txt", false)],
            2,
        );
        let locate_id = shell.read_with(&vcx, |shell, _| {
            shell.panes[0]
                .as_ref()
                .unwrap()
                .nav
                .anchor
                .as_ref()
                .and_then(|anchor| anchor.locate)
        });
        if let Some(id) = locate_id {
            vcx.update(|window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.receive(
                        0,
                        crate::backend::Event::Located(crate::backend::Located {
                            directory: "/files".into(),
                            path: String::new(),
                            index: -1,
                            id: Some(id),
                            transfer: 0,
                            ok: true,
                            matches: vec![("/files/alpha".into(), 0), ("/files/beta".into(), 1)],
                        }),
                        window,
                        cx,
                    );
                });
            });
            vcx.run_until_parked_with_frame();
        }
        let _ = sent();
        vcx.simulate_keystrokes("d");
        let trashed = sent().iter().any(|line| line.contains(r#""c":"trash""#));
        assert_eq!(
            trashed, !replaced,
            "replaced={replaced}: marked dd must carry only when the exact target set matches"
        );
    }
}
