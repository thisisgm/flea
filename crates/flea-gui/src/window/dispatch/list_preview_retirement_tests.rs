use super::{
    super::{answer, ask, file, meta, thumbed},
    draw,
    lifecycle::{edit, play_video},
    open, sent, shown,
};
use crate::{backend::Event, window::selection_preview::RefinementMode};
use flea::protocol::Reply;
use gpui::TestAppContext;
use std::time::Duration;

#[gpui::test]
fn fast_list_tab_switch_retires_media_before_filesystem_classification(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let player = play_video(&shell, cx);
    assert!(cx.debug_bounds("column-preview-transport").is_some());
    let view = shell.read_with(cx, |shell, _| shell.selection_preview(0).unwrap());

    edit(&shell, cx, |shell, window, cx| {
        shell.open_tab(0, "/next".into(), window, cx)
    });
    assert_eq!(
        view.read_with(cx, |view, _| view.refinement_mode),
        RefinementMode::Navigating
    );
    assert!(player.read_with(cx, |player, _| player.subject.is_none()));
    edit(&shell, cx, |shell, window, cx| {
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
    draw(cx);
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert_eq!(pane.path(), "/next");
        assert_eq!(pane.held.listing, 2);
        assert!(!pane.busy());
    });
    assert!(ask(&sent(), "fsinfo").contains("fsinfo"));
    assert!(view.read_with(cx, |view, _| view.drawn.is_none()));

    cx.executor()
        .advance_clock(Duration::from_millis(crate::pane::swap::CAP_MS + 1));
    draw(cx);
    cx.update(|window, cx| view.update(cx, |view, cx| view.play_pause(window, cx)));
    assert!(view.read_with(cx, |view, _| {
        view.mounted_kind().is_none() && view.pending.is_none() && view.play_rect.borrow().is_none()
    }));
    assert!(cx.debug_bounds("column-preview-name").is_none());
    assert!(cx.debug_bounds("column-preview-transport").is_none());

    answer(
        &shell,
        cx,
        r#"{"t":"fsinfo","path":"/next","fs":"tmpfs","dev":1,"total":100,"free":90,"class":"local"}"#,
    );
    draw(cx);
    let lines = sent();
    meta(&shell, cx, &lines, r#","w":2,"h":2"#);
    thumbed(&shell, cx, &lines, 0, "");
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    assert_eq!(shown(&shell, cx).1, "next.png");
    assert!(view.read_with(cx, |view, _| {
        view.drawn.as_ref().unwrap().subject.directory == "/next"
    }));
}
