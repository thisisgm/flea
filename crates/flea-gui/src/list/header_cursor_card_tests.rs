//! Mounted List header cursor suppression when Jobs or a card holds keyboard input.
use super::{column_edge, cursor_style, draw, header_hot};
use crate::{
    backend::{Backend, Event},
    list::{columns::Column, pane::Held},
    state::{tests::shell_with, Shell},
    window::root::Root,
};
use flea::protocol::RowFacts;
use gpui::{
    point, px, size, AppContext, Entity, Modifiers, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use std::{rc::Rc, time::Duration};

fn mounted_root(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    VisualTestContext,
    impl FnMut() -> Option<String>,
) {
    let (backend, received) = Backend::test_operation_channel();
    let (root, mut cx) = cx.add_window_view(|window, cx| {
        let shell = cx.new(|cx| {
            let mut shell = shell_with(backend, cx);
            shell.launch.settings.data =
                flea::jsondoc::parse(r#"{"preview":{"thumbnails":"off"}}"#).unwrap();
            let rows = vec![
                RowFacts {
                    name: "alpha.txt".into(),
                    size: 123_456,
                    ..Default::default()
                },
                RowFacts {
                    name: "beta.txt".into(),
                    size: 987_654_321,
                    ..Default::default()
                },
            ];
            if let Some(left) = shell.panes[0].as_mut() {
                left.pane.held = Rc::new(Held {
                    listing: left.pane.held.listing,
                    total: rows.len(),
                    start: 0,
                    rows,
                });
            }
            shell
        });
        let focus = shell.read(cx).focus.clone();
        window.focus(&focus, cx);
        Root { shell }
    });
    let shell = root.read_with(&cx, |root, _| root.shell.clone());
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(1100.), px(600.)));
    cx.run_until_parked();
    draw(&mut cx);
    (shell, cx, received)
}

fn draw_live(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
}

fn hover_live(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    draw_live(cx);
}

fn op_line(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, Event::Operations(line.into()), window, cx);
        });
    });
    draw_live(cx);
}

fn toggle_jobs_fold(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        let overlay = shell
            .read(cx)
            .operation_view(0)
            .expect("mounted operation overlay");
        overlay.update(cx, |overlay, cx| overlay.fold_jobs(cx));
    });
    draw_live(cx);
}

#[gpui::test]
fn list_header_suppresses_resize_cursor_while_jobs_card_is_open(cx: &mut TestAppContext) {
    let (shell, mut cx, _received) = mounted_root(cx);
    let size_edge = column_edge(&shell, &cx, Column::Size);
    let date_edge = column_edge(&shell, &cx, Column::Date);

    // Baseline before Jobs opens: Size edge exposes ResizeLeftRight and hover hairline.
    hover_live(&mut cx, size_edge);
    assert_eq!(cursor_style(&cx).as_deref(), Some("ResizeLeftRight"));
    assert_eq!(header_hot(&shell, &cx), Some(Column::Size));

    // Open the non-modal Jobs card while leaving the List header exposed at the top.
    op_line(
        &shell,
        &mut cx,
        r#"{"t":"transferstarted","id":13,"n":1,"moving":false}"#,
    );
    op_line(
        &shell,
        &mut cx,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copying alpha.txt","state":"running","done":0,"total":1}}"#,
    );
    cx.advance_clock(Duration::from_millis(150));
    draw_live(&mut cx);

    shell.read_with(&cx, |shell, cx| {
        assert!(shell.jobs_card_showing(cx), "Jobs card must be showing");
        assert!(
            shell.card_holds_keyboard(cx),
            "Jobs card must block header input via card_holds_keyboard"
        );
    });
    let jobs = cx
        .debug_bounds("op1-jobs")
        .expect("mounted Jobs card must be painted");
    assert!(
        !jobs.contains(&size_edge) && !jobs.contains(&date_edge),
        "List header divider edges must remain exposed outside Jobs card bounds"
    );

    // Exposed Size and Date divider edges must suppress ResizeLeftRight and hover hairline.
    for (label, edge) in [
        ("Size", size_edge),
        ("Size -4px", size_edge + point(px(-4.), px(0.))),
        ("Date", date_edge),
    ] {
        hover_live(&mut cx, edge);
        assert_eq!(
            cursor_style(&cx),
            None,
            "{label} header divider must not show ResizeLeftRight while Jobs card is open"
        );
        assert_eq!(
            header_hot(&shell, &cx),
            None,
            "{label} header divider must keep header.hot cleared while Jobs card is open"
        );
    }

    // Folding Jobs closes the card and restores ResizeLeftRight + hover hairline on Size edge.
    toggle_jobs_fold(&shell, &mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.jobs_card_showing(cx), "folded Jobs card must hide");
        assert!(!shell.card_holds_keyboard(cx));
    });
    assert!(cx.debug_bounds("op1-jobs").is_none());
    hover_live(&mut cx, size_edge);
    assert_eq!(
        cursor_style(&cx).as_deref(),
        Some("ResizeLeftRight"),
        "closing Jobs via fold must restore ResizeLeftRight on Size header divider"
    );
    assert_eq!(header_hot(&shell, &cx), Some(Column::Size));

    // Unfolding Jobs again suppresses ResizeLeftRight + hover hairline on the cached Shell.
    toggle_jobs_fold(&shell, &mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(shell.jobs_card_showing(cx), "unfolded Jobs card must show");
        assert!(shell.card_holds_keyboard(cx));
    });
    assert!(cx.debug_bounds("op1-jobs").is_some());
    hover_live(&mut cx, size_edge);
    assert_eq!(
        cursor_style(&cx),
        None,
        "unfolding Jobs must suppress ResizeLeftRight on Size header divider"
    );
    assert_eq!(header_hot(&shell, &cx), None);

    // Finishing and clearing Jobs (past minimum hold) restores ResizeLeftRight + hover hairline.
    op_line(
        &shell,
        &mut cx,
        r#"{"t":"job","job":{"id":13,"kind":"copy","head":"Copied alpha.txt","state":"done","done":1,"total":1}}"#,
    );
    op_line(
        &shell,
        &mut cx,
        r#"{"t":"transferdone","id":13,"ok":1,"failed":0}"#,
    );
    op_line(&shell, &mut cx, r#"{"t":"jobs","jobs":[]}"#);
    cx.advance_clock(Duration::from_millis(120));
    draw_live(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        assert!(!shell.jobs_card_showing(cx));
        assert!(!shell.card_holds_keyboard(cx));
    });
    hover_live(&mut cx, size_edge);
    assert_eq!(
        cursor_style(&cx).as_deref(),
        Some("ResizeLeftRight"),
        "clearing Jobs must restore ResizeLeftRight on Size header divider"
    );
    assert_eq!(header_hot(&shell, &cx), Some(Column::Size));
}
