//! The List split through the native Root, toolbar, preview renderer and backend seam.
use super::super::{
    rename_tests::draw,
    test_shell::{land, land_on, open_root_with, row, sent, set_cursor},
};
use crate::{
    backend::Event,
    state::Shell,
    window::{
        composition::Geometry,
        list_preview::{DEFAULT_SHARE, DIVIDER_WIDTH, LIST_MIN_WIDTH, MIN_ROOM, PREVIEW_MIN_WIDTH},
        selection_preview::Kind,
        startup::View,
        u07_tests::{press, read},
    },
};
use flea::{jsondoc::Json, protocol::RowFacts};
use gpui::{
    div, point, px, size, AppContext, Entity, IntoElement, Modifiers, MouseButton, Render,
    TestAppContext, VisualTestContext, Window,
};
use std::time::Duration;

fn open(cx: &mut TestAppContext, settings: &str) -> (Entity<Shell>, VisualTestContext) {
    let (shell, mut cx) = open_root_with(cx, settings, None);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data =
            flea::uistate::from_file(&flea::jsondoc::render(&shell.launch.settings.data));
    });
    draw(&mut cx);
    (shell, cx)
}

fn geometry(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Geometry {
    cx.update(|window, cx| shell.read(cx).geometry(window))
}

fn setting(shell: &Entity<Shell>, cx: &VisualTestContext, key: &str) -> Json {
    shell.read_with(cx, |shell, _| {
        shell
            .launch
            .settings
            .data
            .get("preview")
            .and_then(|preview| preview.get(key))
            .cloned()
            .unwrap_or(Json::Null)
    })
}

fn enabled(shell: &Entity<Shell>, cx: &VisualTestContext) -> (bool, bool) {
    (
        setting(shell, cx, "list").as_bool() == Some(true),
        setting(shell, cx, "column").as_bool() != Some(false),
    )
}

fn saved_width(shell: &Entity<Shell>, cx: &VisualTestContext) -> f64 {
    setting(shell, cx, "listWidth").as_f64().unwrap_or(0.)
}

fn revision(shell: &Entity<Shell>, cx: &VisualTestContext) -> u64 {
    shell.read_with(cx, |shell, _| shell.settings.revision)
}

fn toolbar(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let at = read(shell, cx, "chromeButtonCentre", &["eye"]);
    press(cx, &at, 1);
    draw(cx);
}

#[gpui::test]
fn list_preview_opt_in_through_key_and_toolbar_tracks_the_active_view(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"column":false}"#);
    land(&shell, &mut cx, "/files", vec![row("photos", true)], 1);
    assert_eq!(enabled(&shell, &cx), (false, false));
    let initial = geometry(&shell, &mut cx);
    assert!(initial.list_preview.is_none());
    assert_eq!(
        initial.panes[0].width,
        initial.status.width - initial.panes[0].x
    );
    assert!(shell.read_with(&cx, |shell, _| shell.selection_preview(0).is_none()));
    assert!(!sent().iter().any(|line| line.contains(r#""c":"meta""#)));

    cx.simulate_keystrokes("alt-p");
    draw(&mut cx);
    assert_eq!(enabled(&shell, &cx), (true, false));
    assert!(read(&shell, &mut cx, "cohesionControls", &[]).contains("Preview pane"));
    assert!(cx.debug_bounds("list-preview-folder").is_some());
    toolbar(&shell, &mut cx);
    assert_eq!(enabled(&shell, &cx), (false, false));
    toolbar(&shell, &mut cx);
    assert_eq!(enabled(&shell, &cx), (true, false));
    cx.simulate_keystrokes("alt-p");
    draw(&mut cx);
    assert_eq!(enabled(&shell, &cx), (false, false));

    shell.update(&mut cx, |shell, cx| {
        shell.view = View::Columns;
        cx.notify();
    });
    draw(&mut cx);
    cx.simulate_keystrokes("alt-p");
    draw(&mut cx);
    assert_eq!(enabled(&shell, &cx), (false, true));
    toolbar(&shell, &mut cx);
    assert_eq!(enabled(&shell, &cx), (false, false));
    toolbar(&shell, &mut cx);
    assert_eq!(enabled(&shell, &cx), (false, true));
    cx.simulate_keystrokes("alt-p");
    draw(&mut cx);
    assert_eq!(enabled(&shell, &cx), (false, false));

    shell.update(&mut cx, |shell, cx| {
        shell.view = View::Dual;
        cx.notify();
    });
    draw(&mut cx);
    cx.simulate_keystrokes("alt-p");
    assert_eq!(enabled(&shell, &cx), (false, false));
    assert!(read(&shell, &mut cx, "chromeButtonCentre", &["eye"]).is_empty());
}

struct Cover;

impl Render for Cover {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn list_preview_collapses_at_the_room_threshold_and_never_appears_on_covers(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true,"grid":true}"#);
    land(&shell, &mut cx, "/files", vec![row("photos", true)], 1);
    let wide = geometry(&shell, &mut cx);
    assert!(wide.list_preview.is_some());
    cx.update(|window, cx| {
        let shell = shell.read(cx);
        assert_eq!(
            shell.geometry_for(View::Grid, window).list_preview,
            wide.list_preview
        );
        for view in [View::Columns, View::Dual] {
            assert!(shell.geometry_for(view, window).list_preview.is_none());
        }
    });

    let rail = wide.panes[0].x;
    let resize = |room: f32, cx: &mut VisualTestContext| {
        cx.simulate_resize(size(px(rail + room), px(700.)));
        draw(cx);
        let geometry = geometry(&shell, cx);
        assert_eq!(geometry.status.width - geometry.panes[0].x, room);
        geometry.list_preview
    };
    let threshold = resize(MIN_ROOM, &mut cx);
    assert_eq!(threshold.unwrap().width, PREVIEW_MIN_WIDTH);
    assert!(resize(MIN_ROOM - DIVIDER_WIDTH, &mut cx).is_none());
    assert!(cx.debug_bounds("list-preview-divider").is_none());
    assert!(enabled(&shell, &cx).0);
    assert!(!read(&shell, &mut cx, "chromeButtonCentre", &["eye"]).is_empty());
    assert_eq!(resize(MIN_ROOM, &mut cx), threshold);
    assert_eq!(resize(wide.status.width - rail, &mut cx), wide.list_preview);

    shell.update(&mut cx, |shell, cx| {
        shell.slots.covers[0] = Some(cx.new(|_| Cover).into());
        cx.notify();
    });
    draw(&mut cx);
    let covered = geometry(&shell, &mut cx);
    assert!(covered.list_preview.is_none());
    assert_eq!(covered.panes[0].width, wide.status.width - wide.panes[0].x);
    assert!(cx.debug_bounds("list-preview-divider").is_none());
}

#[gpui::test]
fn list_preview_divider_clamps_live_saves_once_and_resets(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true,"width":44}"#);
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    let before = geometry(&shell, &mut cx);
    let rect = before.list_preview.unwrap();
    let room = before.status.width - before.panes[0].x;
    let max = room - LIST_MIN_WIDTH - DIVIDER_WIDTH;
    assert_eq!(
        rect.width,
        (room * DEFAULT_SHARE).clamp(PREVIEW_MIN_WIDTH, max).floor()
    );
    let y = px(rect.y + 50.);
    let at = point(px(before.list_preview_edge_x.unwrap() + 2.), y);
    let right = point(px(before.status.width - 2.), y);
    let left = point(px(before.panes[0].x), y);

    let revision = revision(&shell, &cx);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert!(shell.read_with(&cx, |shell, _| shell.list_preview.drag.is_some()));
    cx.simulate_mouse_move(right, Some(MouseButton::Left), Modifiers::none());
    draw(&mut cx);
    assert_eq!(
        geometry(&shell, &mut cx).list_preview.unwrap().width,
        PREVIEW_MIN_WIDTH
    );
    cx.simulate_mouse_move(left, Some(MouseButton::Left), Modifiers::none());
    draw(&mut cx);
    assert_eq!(
        geometry(&shell, &mut cx).list_preview.unwrap().width,
        max.floor()
    );
    assert_eq!(saved_width(&shell, &cx), 0.);
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.settings.revision),
        revision
    );
    // A captured pointer can leave its last hover set until mouse-up reconciles the final position.
    shell.update(&mut cx, |shell, _| shell.list_preview.hovered = true);
    cx.simulate_mouse_up(left, MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert_eq!(
        saved_width(&shell, &cx),
        (100. * max.floor() / room).ceil() as f64
    );
    assert!(!shell.read_with(&cx, |shell, _| shell.list_preview.hovered));
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.settings.revision),
        revision + 1
    );
    let edge = geometry(&shell, &mut cx).list_preview_edge_x.unwrap();
    press(&mut cx, &format!("{} {}", edge + 2., f32::from(y)), 2);
    draw(&mut cx);
    assert_eq!(saved_width(&shell, &cx), 0.);
    assert_eq!(geometry(&shell, &mut cx).list_preview, Some(rect));
    assert_eq!(setting(&shell, &cx, "width").as_f64(), Some(44.));
}

fn folder(name: &str) -> RowFacts {
    RowFacts {
        inline: Some(4096),
        mode: 0o40755,
        real_modes: true,
        mtime: 1740000000,
        ..row(name, true)
    }
}

fn shown(shell: &Entity<Shell>, cx: &VisualTestContext) -> (Kind, String, u64) {
    shell.read_with(cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap();
        let frame = preview.read(cx).drawn.as_ref().unwrap();
        (frame.kind, frame.subject.row.name.clone(), frame.generation)
    })
}

#[gpui::test]
fn list_preview_folder_facts_are_selectable_and_empty_keeps_the_divider(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(
        cx,
        r#""view":"list","preview":{"list":true,"loadOn":"manual"}"#,
    );
    land(&shell, &mut cx, "/files", vec![folder("photos-folder")], 1);
    let split = geometry(&shell, &mut cx).list_preview;
    let (kind, name, token) = shown(&shell, &cx);
    assert_eq!((kind, name.as_str()), (Kind::Folder, "photos-folder"));
    let owner = format!(r#"{{"t":"meta","row":0,"token":{token},"owner":"local-user"}}"#);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(0, Event::Producer(owner), window, cx);
        })
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("list-preview-folder").is_some());
    let values = shell.read_with(&cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap();
        let preview = preview.read(cx);
        preview.facts(preview.drawn.as_ref().unwrap(), cx)
    });
    assert!(values.iter().any(|(_, value)| value.contains("local-user")));
    assert!(values.len() >= 4, "{values:?}");

    let at = cx.debug_bounds("column-preview-name").unwrap();
    let start = point(at.left() + px(0.5), at.center().y);
    let end = point(at.right() - px(1.), at.center().y);
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::none());
    assert!(!cx.update(|_, cx| cx.has_active_drag()));
    cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
    cx.simulate_keystrokes("ctrl-c");
    let copied = cx.update(|_, cx| {
        cx.read_clipboard(gpui::ClipboardKind::Standard)
            .and_then(|item| item.text())
    });
    assert_eq!(copied.as_deref(), Some("photos-folder"));
    assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));
    cx.simulate_keystrokes("ctrl-tab");
    assert!(cx.update(|window, cx| shell
        .read(cx)
        .selection_preview(0)
        .unwrap()
        .read(cx)
        .focus
        .is_focused(window)));
    cx.simulate_keystrokes("escape escape");
    assert!(cx.update(|window, cx| shell.read(cx).focus.is_focused(window)));

    land(&shell, &mut cx, "/files", vec![], 2);
    assert!(cx.debug_bounds("list-preview-empty").is_some());
    assert!(cx.debug_bounds("list-preview-divider").is_some());
    assert_eq!(geometry(&shell, &mut cx).list_preview, split);
}

#[gpui::test]
fn list_preview_keeps_the_drawn_frame_across_rapid_steps_misses_and_refresh(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, r#""view":"list","preview":{"list":true}"#);
    let first = shell.read_with(&cx, |shell, _| {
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
    let mut rows = vec![
        folder("one"),
        folder("two"),
        folder("three"),
        folder("four"),
    ];
    rows.extend((4..first).map(|at| folder(&format!("folder-{at}"))));
    land_on(&shell, &mut cx, 0, "/files", rows, first + 10, 1);
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    let two = shown(&shell, &cx);
    assert_eq!(two.1, "two");
    cx.advance_clock(Duration::from_millis(20));
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    let three = shown(&shell, &cx);
    assert_eq!(three.1, "three");
    cx.advance_clock(Duration::from_millis(20));
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    assert_eq!(shown(&shell, &cx), three);
    cx.advance_clock(Duration::from_millis(80));
    draw(&mut cx);
    let four = shown(&shell, &cx);
    assert_eq!(four.1, "four");
    set_cursor(&shell, &mut cx, first + 5);
    draw(&mut cx);
    assert_eq!(shown(&shell, &cx), four);
    assert!(cx.debug_bounds("list-preview-folder").is_some());

    set_cursor(&shell, &mut cx, 3);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let host = shell.panes[0].as_mut().unwrap();
            assert!(host
                .nav
                .reread(&mut host.pane, &host.selected, false, false));
            shell.run_navigation(0, window, cx);
        })
    });
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| shell.panes[0]
        .as_ref()
        .unwrap()
        .pane
        .swap
        .retains_rows()));
    assert_eq!(shown(&shell, &cx), four);
}

#[path = "list_preview_keys_tests.rs"]
mod keys;

#[path = "list_preview_divider_tests.rs"]
mod divider;

#[path = "list_preview_lifecycle_tests.rs"]
mod lifecycle;

#[path = "list_preview_retirement_tests.rs"]
mod retirement;

#[path = "list_preview_raster_tests.rs"]
mod raster;

#[path = "grid_preview_tests.rs"]
mod grid_preview;
