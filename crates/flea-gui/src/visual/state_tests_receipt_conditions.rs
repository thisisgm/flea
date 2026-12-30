use super::*;

#[gpui::test]
fn mismatched_client_size_withholds_the_receipt_until_the_deadline(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    let (event, receive) = scene_call(
        "g1-01-list-r0",
        r#"{"path":"/files","width":1099,"height":700}"#,
    );
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            forget_drawn(shell);
            shell.ipc(event, window, cx)
        })
    });
    for _ in 0..3 {
        draw_frame(&entity, &mut cx);
    }
    assert!(receive.try_recv().is_err());
    entity.update(&mut cx, |shell, _| {
        assert_eq!(
            drawn_cursor(shell),
            Some(0),
            "the window drew frames for the pending scene"
        );
        assert!(shell.visual.receipt.is_none());
    });
    cx.advance_clock(std::time::Duration::from_millis(1501));
    cx.run_until_parked();
    let reply = receive.try_recv().unwrap().reply;
    assert_eq!(reply.code, 2);
    assert!(reply.stderr.contains("not presented"));
}

#[gpui::test]
fn frames_without_a_scene_queue_no_visual_work(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    for _ in 0..3 {
        assert_eq!(draw_frame(&entity, &mut cx), 0);
    }
    entity.update(&mut cx, |shell, _| {
        assert!(shell.visual.awaiting.is_none() && shell.visual.presented.is_none());
        assert!(shell.visual.probe.empty());
        assert!(shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow()
            .probe
            .is_none());
    });
}

#[gpui::test]
fn manifest_cursor_and_selection_reach_the_focused_pane(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    let spec = crate::visual::contract::Spec::parse(
        &std::process::id().to_string(),
        "g1-01-list-r0",
        r#"{"path":"/files"}"#,
    )
    .unwrap();
    assert_eq!((spec.cursor, spec.selection.as_slice()), (0, &[][..]));
    let (event, receive) = scene_call("g1-01-list-r0", r#"{"path":"/files"}"#);
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            host.pane.cursor = 5;
            *host.selected = vec![1, 2];
            shell.ipc(event, window, cx);
            let host = shell.panes[0].as_ref().unwrap();
            assert_eq!((host.pane.cursor, host.selected.as_slice()), (0, &[][..]));
        })
    });
    draw_frame(&entity, &mut cx);
    let receipt = flea::jsondoc::parse(&receive.try_recv().unwrap().reply.stdout).unwrap();
    assert_eq!(receipt.get("selection"), Some(&Json::Arr(Vec::new())));
}

fn scene_spec(path: &str, key: &str, value: &str) -> crate::visual::contract::Spec {
    let mut scene = flea::jsondoc::parse(
        r#"{"view":"list","corner_radius":0,"density":"compact","caret_blink":false,"reduced_motion":true,"cursor":0,"selection":[],"text_size":14}"#,
    )
    .unwrap();
    if let Json::Obj(pairs) = &mut scene {
        pairs.retain(|(name, _)| name != key);
        pairs.push((key.into(), flea::jsondoc::parse(value).unwrap()));
    }
    let settings = flea::jsondoc::parse(&format!(r#"{{"path":"{path}"}}"#)).unwrap();
    crate::visual::contract::Spec::from_scene("g1-01-list-r0", &scene, &settings).unwrap()
}

pub(in super::super) fn apply(
    entity: &gpui::Entity<Shell>,
    cx: &mut gpui::VisualTestContext,
    spec: crate::visual::contract::Spec,
) -> std::sync::mpsc::Receiver<Answer> {
    let (answer, receive) = std::sync::mpsc::sync_channel(1);
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| shell.apply_scene(spec, answer, window, cx))
    });
    receive
}

fn land_rows(
    entity: &gpui::Entity<Shell>,
    cx: &mut gpui::VisualTestContext,
    path: &str,
    total: usize,
) {
    cx.update(|window, cx| {
        entity.update(cx, |shell, cx| {
            let count = shell.panes[0]
                .as_ref()
                .unwrap()
                .pane
                .first_count()
                .min(total);
            for reply in [
                Reply::Listed {
                    path: path.into(),
                    total,
                },
                Reply::Rows {
                    start: 0,
                    rows: vec![flea::protocol::RowFacts::default(); count],
                    listing: 1,
                },
            ] {
                shell.receive(0, BackendEvent::Reply(reply), window, cx);
            }
        })
    });
}

pub(in super::super) fn expire(
    entity: &gpui::Entity<Shell>,
    cx: &mut gpui::VisualTestContext,
    receive: &std::sync::mpsc::Receiver<Answer>,
) {
    for _ in 0..3 {
        draw_frame(entity, cx);
    }
    assert!(
        receive.try_recv().is_err(),
        "no receipt for a frame that cannot draw the scene"
    );
    cx.advance_clock(std::time::Duration::from_millis(1501));
    cx.run_until_parked();
    let reply = receive.try_recv().unwrap().reply;
    assert_eq!(reply.code, 2);
    assert!(reply.stderr.contains("not presented"), "{reply:?}");
}

#[gpui::test]
fn a_text_size_the_rows_do_not_draw_earns_no_receipt(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    let receive = apply(&entity, &mut cx, scene_spec("/files", "text_size", "16"));
    expire(&entity, &mut cx, &receive);
    entity.update(&mut cx, |shell, _| assert!(shell.visual.receipt.is_none()));
}

#[gpui::test]
fn the_receipt_text_size_is_the_size_the_rows_drew(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    entity.update(&mut cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow_mut()
            .typeface
            .body = px(16.);
    });
    let receive = apply(&entity, &mut cx, scene_spec("/files", "text_size", "14"));
    expire(&entity, &mut cx, &receive);
    entity.update(&mut cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .list
            .borrow_mut()
            .typeface
            .body = px(16.);
    });
    let receive = apply(&entity, &mut cx, scene_spec("/files", "text_size", "16"));
    draw_frame(&entity, &mut cx);
    let receipt = flea::jsondoc::parse(&receive.try_recv().unwrap().reply.stdout).unwrap();
    assert_eq!(receipt.get("text_size").and_then(Json::as_f64), Some(16.));
}

#[gpui::test]
fn a_cursor_after_a_path_change_is_drawn_by_the_receipt_frame(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    let receive = apply(&entity, &mut cx, scene_spec("/other", "cursor", "5"));
    draw_frame(&entity, &mut cx);
    assert!(receive.try_recv().is_err(), "rows have not landed");
    land_rows(&entity, &mut cx, "/other", 40);
    let mut reply = None;
    for _ in 0..4 {
        // Run the callbacks of the frame drawn last, have it presented, then read the cursor that frame's rows drew.
        let (answer, drawn) = cx.update(|window, cx| {
            window.run_next_frame_callbacks(cx);
            entity.update(cx, |shell, _| present(shell, window));
            let drawn = entity.read(cx).panes[0]
                .as_ref()
                .unwrap()
                .list
                .borrow()
                .drawn_cursor;
            (receive.try_recv().ok(), drawn)
        });
        if let Some(answer) = answer {
            assert_eq!(
                drawn,
                Some(5),
                "the frame the receipt names drew the scene's cursor"
            );
            reply = Some(answer.reply);
            break;
        }
        cx.update(|window, cx| {
            window.draw(cx);
            entity.update(cx, |shell, _| commit(shell));
        });
    }
    let reply = reply.expect("a receipt once the rows land");
    assert_eq!(reply.code, 0, "{reply:?}");
    let receipt = flea::jsondoc::parse(&reply.stdout).unwrap();
    assert_eq!(receipt.get("cursor").and_then(Json::as_f64), Some(5.));
    assert_eq!(receipt.get("path"), Some(&Json::Str("/other".into())));
    entity.update(&mut cx, |shell, _| {
        assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, 5)
    });
}

#[gpui::test]
fn a_later_frame_shown_in_place_of_the_awaited_one_earns_no_receipt(cx: &mut TestAppContext) {
    let (entity, mut cx, _requests) = root_shell(cx);
    let (event, receive) = scene_call(
        "g1-01-list-r0",
        r#"{"path":"/files","width":1100,"height":700}"#,
    );
    cx.update(|window, cx| entity.update(cx, |shell, cx| shell.ipc(event, window, cx)));
    assert!(commit_frame(&entity, &mut cx) >= 1);
    entity.update(&mut cx, |shell, _| {
        let awaiting = shell.visual.awaiting.as_ref();
        assert_eq!(
            awaiting.map(|awaiting| awaiting.committed),
            Some(MAPPED + 1)
        );
    });
    // The next frame no longer draws the scene's size, and the compositor discards the awaited frame for it.
    cx.simulate_resize(gpui::size(gpui::px(1099.), gpui::px(700.)));
    assert_eq!(commit_frame(&entity, &mut cx), 0);
    cx.update(|window, cx| entity.update(cx, |shell, _| present(shell, window)));
    assert!(
        receive.try_recv().is_err(),
        "frame {} drew another size",
        MAPPED + 2
    );
    expire(&entity, &mut cx, &receive);
}
