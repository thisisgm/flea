use super::super::super::previewtypes_tests::Decoder;
use super::{
    super::{answer, ask, field, file, meta, thumbed},
    draw, enabled, folder, geometry, land, land_on, open, sent, set_cursor, shown,
};
use crate::{
    g2::media_preview::player::MediaPlayer,
    state::Shell,
    window::{
        selection_preview::{host, Mounted, RefinementMode},
        startup::View,
    },
};
use flea::keys::Context as KeyContext;
use gpui::{
    point, px, size, Bounds, Entity, Modifiers, Pixels, RequestFrameOptions, ScrollDelta,
    ScrollEvent, TestAppContext, TouchPhase, VisualTestContext, Window,
};
use std::{rc::Rc, time::Duration};

const LOCAL_FILESYSTEM: &str =
    r#"{"t":"fsinfo","path":"/files","fs":"tmpfs","dev":1,"total":100,"free":90,"class":"local"}"#;

pub(super) fn edit<R>(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut Shell, &mut Window, &mut gpui::Context<Shell>) -> R,
) -> R {
    cx.update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)))
}

pub(super) fn filter_request(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    query: &str,
) -> (u64, usize, usize) {
    edit(shell, cx, |shell, _, cx| {
        shell.filter_update(
            0,
            |filter, _| {
                filter.start();
                None
            },
            cx,
        );
        shell.filter_update(0, |filter, pane| filter.typed(query, pane), cx);
        shell.filter_update(
            0,
            |filter, pane| {
                filter.commit(pane);
                None
            },
            cx,
        );
        let host = shell.panes[0].as_ref().unwrap();
        (
            host.filter.owner.asked().unwrap().id,
            host.pane.held.listing,
            host.pane.held.total,
        )
    })
}

pub(super) fn land_filter(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    query: &str,
    rows: &str,
    (id, listing, total): (u64, usize, usize),
) {
    answer(
        shell,
        cx,
        &format!(
            r#"{{"t":"filtered","id":{id},"query":"{query}","n":{total},"rows":[{rows}],"ms":0.01,"listing":{listing}}}"#
        ),
    );
    draw(cx);
}

fn focus_preview(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-tab");
    assert!(cx.update(|window, cx| shell
        .read(cx)
        .selection_preview(0)
        .unwrap()
        .read(cx)
        .focus
        .is_focused(window)));
}

fn assert_listing_focus(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        assert!(shell.focus.is_focused(window));
        assert_eq!(shell.keyboard.context, KeyContext::Listing);
    });
}

#[gpui::test]
fn list_preview_zero_match_returns_focus_and_ignores_the_hidden_cursor(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    land(&shell, cx, "/files", vec![folder("photos")], 1);
    let divider = cx.debug_bounds("list-preview-divider").unwrap();
    let request = filter_request(&shell, cx, "zzz");
    focus_preview(&shell, cx);
    let lines = sent();
    assert_eq!(field(ask(&lines, "meta"), "token"), shown(&shell, cx).2);

    let parses = host::PRODUCER_PARSES.get();
    land_filter(&shell, cx, "zzz", "", request);
    assert_eq!(host::PRODUCER_PARSES.get(), parses);
    assert!(cx.debug_bounds("list-preview-empty").is_some());
    assert!(cx.debug_bounds("list-preview-folder").is_none());
    assert_listing_focus(&shell, cx);
    assert!(shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        host.pane.held.row(host.pane.cursor).is_some()
    }));

    cx.simulate_keystrokes("ctrl-tab");
    assert_listing_focus(&shell, cx);
    cx.simulate_keystrokes("ctrl-space");
    draw(cx);
    assert_eq!(cx.debug_bounds("list-preview-divider"), Some(divider));
    assert!(cx.debug_bounds("list-preview-empty").is_some());
    assert!(!sent().iter().any(|line| line.contains(r#""c":"meta""#)));

    edit(&shell, cx, |shell, _, cx| {
        shell.filter_update(
            0,
            |filter, pane| {
                filter.close(pane);
                None
            },
            cx,
        );
    });
    draw(cx);
    assert_eq!(shown(&shell, cx).1, "photos");
    assert!(cx.debug_bounds("list-preview-folder").is_some());
}

#[gpui::test]
fn hiding_a_focused_list_preview_returns_focus_to_the_listing(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    land(&shell, cx, "/files", vec![folder("photos")], 1);
    focus_preview(&shell, cx);
    let rail = geometry(&shell, cx).panes[0].x;
    cx.simulate_resize(size(
        px(rail + super::MIN_ROOM - super::DIVIDER_WIDTH),
        px(700.),
    ));
    draw(cx);
    assert!(cx.debug_bounds("list-preview-divider").is_none());
    assert_listing_focus(&shell, cx);
}

fn submit(cx: &mut VisualTestContext) {
    cx.simulate_frame_request(RequestFrameOptions {
        require_presentation: true,
        ..Default::default()
    });
    cx.run_until_parked();
}

fn scroll(cx: &mut VisualTestContext) {
    let at = cx
        .debug_bounds("list-preview-divider")
        .map_or(point(px(400.), px(400.)), |bounds| {
            point(bounds.left() - px(60.), bounds.center().y)
        });
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-240.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    draw(cx);
    submit(cx);
}

#[gpui::test]
fn hidden_list_preview_skips_work_and_resubscribes_after_collapse_and_in_columns(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"column":true}"#);
    cx.enable_frame_feedback();
    cx.update(|window, _| window.activate_window());
    let first = shell.read_with(cx, |shell, _| {
        shell.panes[0]
            .as_ref()
            .unwrap()
            .pane
            .swap
            .pending
            .as_ref()
            .unwrap()
            .first
    });
    let rows = std::iter::once(file("clip.mp4", "video-x-generic", "Video", 0o100644))
        .chain((1..first).map(|index| folder(&format!("photo-{index}"))))
        .collect();
    land_on(&shell, cx, 0, "/files", rows, 10000, 1);
    cx.simulate_keystrokes("alt-p");
    draw(cx);
    let view = shell.read_with(cx, |shell, _| shell.selection_preview(0).unwrap());
    let scans = |cx: &VisualTestContext| view.read_with(cx, |view, _| view.frames.borrow().scans);
    scroll(cx);
    assert!(
        scans(cx) > 0,
        "visible feedback enters the preview observer"
    );
    let parses = host::PRODUCER_PARSES.get();
    answer(
        &shell,
        cx,
        r#"{"t":"meta","row":0,"token":99,"owner":"unknown"}"#,
    );
    assert_eq!(host::PRODUCER_PARSES.get(), parses + 1);
    ask(&sent(), "fsinfo");

    cx.simulate_keystrokes("alt-p");
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.visible || view.frame_feedback.is_some()));
    host::PATH_COPIES.set(0);
    host::PRODUCER_PARSES.set(0);
    let hidden_scans = scans(cx);
    answer(&shell, cx, LOCAL_FILESYSTEM);
    let before = cx.update(|window, _| window.presented_frames().unwrap().committed);
    scroll(cx);
    let request = filter_request(&shell, cx, "photo");
    let indices = (0..4096)
        .map(|row| row.to_string())
        .collect::<Vec<_>>()
        .join(",");
    land_filter(&shell, cx, "photo", &indices, request);
    answer(
        &shell,
        cx,
        r#"{"t":"meta","row":0,"token":99,"owner":"late"}"#,
    );
    scroll(cx);
    assert_eq!(
        shell.read_with(cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .filter
            .shown_total(10000)),
        4096
    );
    assert!(cx.update(|window, _| window.presented_frames().unwrap().committed) > before);
    assert_eq!(host::PATH_COPIES.get(), 0);
    assert_eq!(host::PRODUCER_PARSES.get(), 0);
    assert_eq!(scans(cx), hidden_scans);
    set_cursor(&shell, cx, 0);
    cx.simulate_keystrokes("alt-p");
    draw(cx);
    let rail = geometry(&shell, cx).panes[0].x;
    cx.simulate_resize(size(
        px(rail + super::MIN_ROOM - super::DIVIDER_WIDTH),
        px(700.),
    ));
    draw(cx);
    assert!(!view.read_with(cx, |view, _| view.visible || view.frame_feedback.is_some()));
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(cx);
    submit(cx);
    assert!(view.read_with(cx, |view, _| view.visible && view.frame_feedback.is_some()));
    assert!(scans(cx) > hidden_scans);
    ask(&sent(), "fsinfo");

    edit(&shell, cx, |shell, _, cx| {
        shell.filter_update(
            0,
            |filter, pane| {
                filter.close(pane);
                None
            },
            cx,
        );
    });
    edit(&shell, cx, |shell, _, cx| {
        shell.view = View::Columns;
        cx.notify();
    });
    draw(cx);
    submit(cx);
    assert_eq!(enabled(&shell, cx), (true, true));
    assert!(cx.debug_bounds("list-preview-divider").is_none());
    view.read_with(cx, |view, _| {
        assert_eq!(view.mode, View::Columns);
        assert!(view.visible && view.frame_feedback.is_some());
    });
    answer(&shell, cx, LOCAL_FILESYSTEM);
    draw(cx);
    let lines = sent();
    meta(&shell, cx, &lines, r#","w":2,"h":2,"ms":4000"#);
    thumbed(&shell, cx, &lines, 0, "");
    draw(cx);
    assert_eq!(shown(&shell, cx).1, "clip.mp4");
}

pub(super) fn play_video(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<MediaPlayer> {
    land(
        shell,
        cx,
        "/files",
        vec![file("clip.mp4", "video-x-generic", "Video", 0o100644)],
        1,
    );
    assert!(ask(&sent(), "fsinfo").contains("fsinfo"));
    answer(shell, cx, LOCAL_FILESYSTEM);
    draw(cx);
    let lines = sent();
    let token = field(ask(&lines, "meta"), "token");
    meta(shell, cx, &lines, r#","w":2,"h":2,"ms":4000"#);
    thumbed(shell, cx, &lines, 0, "");
    cx.executor().advance_clock(Duration::from_millis(200));
    draw(cx);
    assert_eq!(shown(shell, cx).2, token);

    let decoder = Decoder::default();
    let view = shell.read_with(cx, |shell, _| shell.selection_preview(0).unwrap());
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.set_media_backend(Rc::new(decoder.clone()));
            view.play_pause(window, cx);
        });
    });
    draw(cx);
    assert_eq!(*decoder.started.borrow(), 1);
    view.read_with(cx, |view, cx| {
        let Some((_, Mounted::Media(Some(player)))) = view.mounted_kind() else {
            panic!("a media player is mounted");
        };
        assert_eq!(
            player.read(cx).status(),
            flea::ui_logic_media_preview::player::Status::Playing
        );
        player.clone()
    })
}

#[gpui::test]
fn slow_list_tab_switch_stops_media_and_retires_the_outgoing_frame(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let player = play_video(&shell, cx);
    let prior = shown(&shell, cx);
    assert!(cx.debug_bounds("column-preview-transport").is_some());

    edit(&shell, cx, |shell, window, cx| {
        shell.open_tab(0, "/next".into(), window, cx)
    });
    draw(cx);
    let view = shell.read_with(cx, |shell, _| shell.selection_preview(0).unwrap());
    view.read_with(cx, |view, _| {
        assert_eq!(view.refinement_mode, RefinementMode::Navigating);
        assert!(view.drawn.as_ref().unwrap().image.is_some());
    });
    assert_eq!(shown(&shell, cx), prior);
    assert!(player.read_with(cx, |player, _| player.subject.is_none()));
    cx.update(|window, cx| view.update(cx, |view, cx| view.play_pause(window, cx)));
    assert!(view.read_with(cx, |view, _| matches!(
        view.mounted_kind(),
        Some((_, Mounted::Media(None)))
    )));

    cx.executor()
        .advance_clock(Duration::from_millis(crate::pane::swap::CAP_MS + 1));
    draw(cx);
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.pane.busy() && host.pane.held.rows.is_empty());
    });
    assert!(view.read_with(cx, |view, _| view.drawn.is_none()
        && view.play_rect.borrow().is_none()));
    assert!(cx.debug_bounds("column-preview-name").is_none());
    assert!(cx.debug_bounds("column-preview-transport").is_none());
    land(&shell, cx, "/next", vec![folder("destination")], 2);
    assert_eq!(shown(&shell, cx).1, "destination");
}

pub(super) fn assert_inside(cx: &mut VisualTestContext, items: &[&'static str]) {
    let outer = cx.debug_bounds("column-preview").unwrap();
    for item in items {
        let bounds: Bounds<Pixels> = cx
            .debug_bounds(item)
            .unwrap_or_else(|| panic!("{item} missing"));
        assert!(
            bounds.left() > outer.left()
                && bounds.right() < outer.right()
                && bounds.top() > outer.top()
                && bounds.bottom() < outer.bottom(),
            "{item} {bounds:?} extends beyond {outer:?}"
        );
    }
}
