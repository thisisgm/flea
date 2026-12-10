//! Mounted List-preview splitter tests: default-off, narrow cutoff, drag clamps, saved width, double-click reset, and Alt+P.
use crate::{
    backend::Backend,
    state::{tests::shell_with, Shell},
    window::startup::View,
};
use flea::jsondoc::Json;
use gpui::{
    point, px, size, AppContext, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent,
    TestAppContext, VisualTestContext, WindowHandle,
};

fn open(
    cx: &mut TestAppContext,
    width: f32,
    list_on: bool,
    list_width: Option<u32>,
) -> WindowHandle<Shell> {
    let (backend, _requests) = Backend::test_channel();
    cx.open_window(size(px(width), px(700.)), |window, cx| {
        let mut shell = shell_with(backend, cx);
        shell.view = View::List;
        let mut preview = vec![
            ("column".into(), Json::Bool(true)),
            ("list".into(), Json::Bool(list_on)),
        ];
        if let Some(w) = list_width {
            preview.push(("listWidth".into(), Json::Num(w.to_string())));
        }
        shell.change_settings(
            Json::Obj(vec![("preview".into(), Json::Obj(preview))]),
            window,
            cx,
        );
        window.focus(&shell.focus, cx);
        shell
    })
}

fn draw(cx: &mut TestAppContext, handle: WindowHandle<Shell>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

fn saved_list_width(cx: &mut TestAppContext, handle: WindowHandle<Shell>) -> Option<f64> {
    handle.read_with(cx, |shell, _| list_width(shell)).unwrap()
}

fn list_width(shell: &Shell) -> Option<f64> {
    shell
        .launch
        .settings
        .data
        .get("preview")
        .and_then(|p| p.get("listWidth"))
        .and_then(Json::as_f64)
}

#[gpui::test]
fn default_off_layout_and_narrow_window_cutoff_omit_list_preview(cx: &mut TestAppContext) {
    let off = open(cx, 1200., false, None);
    let side_off = off
        .update(cx, |shell, window, _| shell.geometry(window).side)
        .unwrap();
    assert!(side_off.is_none(), "preview beside List is off by default");

    let narrow = open(cx, 380., true, None);
    let side_narrow = narrow
        .update(cx, |shell, window, _| shell.geometry(window).side)
        .unwrap();
    assert!(
        side_narrow.is_none(),
        "a narrow window drops the side preview below the minimum cutoff"
    );

    let wide = open(cx, 1200., true, Some(40));
    let geom = wide
        .update(cx, |shell, window, _| shell.geometry(window))
        .unwrap();
    let side = geom.side.expect("wide window draws side preview");
    assert!(side.width > 0. && geom.panes[0].width > 0.);
    assert_eq!(side.x, geom.panes[0].x + geom.panes[0].width + 1.);
}

#[gpui::test]
fn splitter_drag_clamps_width_and_release_saves_preview_list_width(cx: &mut TestAppContext) {
    let handle = open(cx, 1200., true, Some(40));
    draw(cx, handle);

    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let modifiers = Modifiers::none();
    let left = MouseButton::Left;
    for (x, live, before, saved) in [(0., 0.7, 40., 70.), (1199., 0.2, 70., 20.)] {
        let edge = visual
            .debug_bounds("list-side-edge")
            .expect("splitter edge drawn");
        let at = edge.center();
        let outside = point(px(x), at.y);
        assert!(!edge.contains(&outside));
        visual.simulate_mouse_move(at, None, modifiers);
        visual.simulate_mouse_down(at, left, modifiers);
        // The first move starts the drag, and the next drives the mounted drag listener.
        visual.simulate_mouse_move(at + point(px(16.), px(0.)), Some(left), modifiers);
        visual.simulate_mouse_move(outside, Some(left), modifiers);
        assert_eq!(
            handle
                .read_with(cx, |shell, _| shell.list_side_live.get())
                .unwrap(),
            Some(live)
        );
        assert_eq!(saved_list_width(cx, handle), Some(before));

        visual.simulate_mouse_up(outside, left, modifiers);
        assert_eq!(
            handle
                .read_with(cx, |shell, _| shell.list_side_live.get())
                .unwrap(),
            None
        );
        assert_eq!(saved_list_width(cx, handle), Some(saved));
        draw(cx, handle);
    }
}

#[gpui::test]
fn double_clicking_splitter_edge_resets_saved_width_to_40(cx: &mut TestAppContext) {
    let handle = open(cx, 1200., true, Some(65));
    draw(cx, handle);
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    let edge = visual
        .debug_bounds("list-side-edge")
        .expect("splitter edge drawn");
    let position = edge.center();
    let modifiers = Modifiers::none();
    let button = MouseButton::Left;
    visual.simulate_mouse_move(position, None, modifiers);
    visual.simulate_click(position, modifiers);
    visual.simulate_event(MouseDownEvent {
        position,
        modifiers,
        button,
        click_count: 2,
        first_mouse: false,
    });
    visual.simulate_event(MouseUpEvent {
        position,
        modifiers,
        button,
        click_count: 2,
    });
    visual.run_until_parked();
    assert_eq!(saved_list_width(cx, handle), Some(40.));
}

#[gpui::test]
fn alt_p_toggles_preview_column_and_hides_list_preview(cx: &mut TestAppContext) {
    let handle = open(cx, 1200., true, Some(40));
    draw(cx, handle);
    assert!(handle
        .update(cx, |shell, window, _| shell.geometry(window).side.is_some())
        .unwrap());
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    visual.simulate_keystrokes("alt-p");
    visual.run_until_parked();
    assert!(
        handle
            .update(cx, |shell, window, _| shell.geometry(window).side.is_none())
            .unwrap(),
        "Alt+P hides the List preview along with the Columns preview"
    );
    visual.simulate_keystrokes("alt-p");
    visual.run_until_parked();
    assert!(
        handle
            .update(cx, |shell, window, _| shell.geometry(window).side.is_some())
            .unwrap(),
        "a second Alt+P brings the List preview back"
    );
}

#[test]
fn hidden_names_and_headings_use_the_quiet_role() {
    let theme = crate::palette::Theme::default();
    let (regular, muted) = (theme.foreground, theme.muted);
    assert_ne!(regular, muted.opacity(0.65));
    for name in [".env", ".config/", "/home/me/.secret"] {
        assert_eq!(
            super::list_side::name_ink(name, regular, muted),
            muted.opacity(0.65),
            "{name}"
        );
    }
    for name in ["photo.png", ".config/visible", ".", ".."] {
        assert_eq!(
            super::list_side::name_ink(name, regular, muted),
            regular,
            "{name}"
        );
    }
}
