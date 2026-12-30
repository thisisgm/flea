use super::{
    super::{answer, ask, file, meta, thumbed},
    draw, folder, land,
    lifecycle::{edit, play_video},
    open, sent, shown,
};
use crate::{
    backend::Event,
    window::selection_preview::{Mounted, RefinementMode},
};
use flea::protocol::Reply;
use gpui::TestAppContext;
use std::time::Duration;

#[gpui::test]
fn fast_list_tab_switch_retires_media_before_filesystem_classification(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let player = play_video(&shell, &mut cx);
    assert!(cx.debug_bounds("column-preview-transport").is_some());
    let view = shell.read_with(&cx, |shell, _| shell.selection_preview(0).unwrap());

    edit(&shell, &mut cx, |shell, window, cx| {
        shell.open_tab(0, "/next".into(), window, cx)
    });
    assert_eq!(
        view.read_with(&cx, |view, _| view.refinement_mode),
        RefinementMode::Navigating
    );
    assert!(player.read_with(&cx, |player, _| player.subject.is_none()));
    edit(&shell, &mut cx, |shell, window, cx| {
        for reply in [
            Reply::Listed {
                path: "/next".into(),
                total: 1,
            },
            Reply::Rows {
                start: 0,
                rows: vec![file("next.png", "image-x-generic", "Image", 0o100644)],
                listing: 2,
            },
        ] {
            shell.receive(0, Event::Reply(reply), window, cx);
        }
    });
    draw(&mut cx);
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.path(), "/next");
        assert_eq!(pane.held.listing, 2);
        assert!(!pane.busy());
    });
    assert!(ask(&sent(), "fsinfo").contains("fsinfo"));
    assert!(view.read_with(&cx, |view, _| view.drawn.is_some()));

    cx.advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.play_pause(window, cx)));
    assert!(view.read_with(&cx, |view, _| {
        view.pending.is_none() && view.play_rect.borrow().is_none()
    }));
    assert!(cx.debug_bounds("column-preview-name").is_some());
    assert!(cx.debug_bounds("column-preview-transport").is_none());

    answer(
        &shell,
        &mut cx,
        r#"{"t":"fsinfo","path":"/next","fs":"tmpfs","dev":1,"total":100,"free":90,"class":"local"}"#,
    );
    draw(&mut cx);
    let lines = sent();
    meta(&shell, &mut cx, &lines, r#","w":2,"h":2"#);
    thumbed(&shell, &mut cx, &lines, 0, "");
    cx.advance_clock(Duration::from_millis(200));
    draw(&mut cx);
    cx.run_until_parked_with_frame();
    assert_eq!(shown(&shell, &cx).1, "next.png");
    assert!(view.read_with(&cx, |view, _| {
        view.drawn.as_ref().unwrap().subject.directory == "/next"
    }));
}

#[gpui::test]
fn slow_list_tab_switch_stops_media_and_replaces_the_outgoing_frame_with_the_mark(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let player = play_video(&shell, &mut cx);
    let prior = shown(&shell, &cx);
    assert!(cx.debug_bounds("column-preview-transport").is_some());

    edit(&shell, &mut cx, |shell, window, cx| {
        shell.open_tab(0, "/next".into(), window, cx)
    });
    draw(&mut cx);
    let view = shell.read_with(&cx, |shell, _| shell.selection_preview(0).unwrap());
    view.read_with(&cx, |view, _| {
        assert_eq!(view.refinement_mode, RefinementMode::Navigating);
        assert!(view.drawn.as_ref().unwrap().image.is_some());
    });
    assert_eq!(shown(&shell, &cx), prior);
    assert!(player.read_with(&cx, |player, _| player.subject.is_none()));
    cx.update(|window, cx| view.update(cx, |view, cx| view.play_pause(window, cx)));
    assert!(view.read_with(&cx, |view, _| matches!(
        view.mounted_kind(),
        Some((_, Mounted::Media(None)))
    )));

    cx.advance_clock(Duration::from_millis(crate::pane::swap::CAP_MS + 1));
    draw(&mut cx);
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.pane.busy() && host.pane.held.rows.is_empty());
    });
    assert!(view.read_with(&cx, |view, _| view.play_rect.borrow().is_none()));
    assert!(cx.debug_bounds("column-preview-loading-mark").is_some());
    assert!(cx.debug_bounds("column-preview-name").is_none());
    assert!(cx.debug_bounds("column-preview-transport").is_none());
    land(&shell, &mut cx, "/next", vec![folder("destination")], 2);
    assert_eq!(shown(&shell, &cx).1, "destination");
}

#[gpui::test]
fn switching_enabled_preview_views_keeps_the_same_loaded_subject(cx: &mut TestAppContext) {
    use crate::window::startup::View;

    let (shell, mut cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"grid":true,"column":true}"#,
    );
    let player = play_video(&shell, &mut cx);
    let generation = shown(&shell, &cx).2;
    for mode in [View::Grid, View::Columns] {
        edit(&shell, &mut cx, |shell, window, cx| {
            shell.set_view(mode, window, cx)
        });
        draw(&mut cx);
        let view = shell.read_with(&cx, |shell, _| shell.selection_preview(0).unwrap());
        view.read_with(&cx, |view, _| {
            assert_eq!(view.mode, mode);
            assert_eq!(view.drawn.as_ref().unwrap().generation, generation);
        });
        assert!(player.read_with(&cx, |player, _| player.subject.is_some()));
    }
}
