use super::{
    draw, enabled, folder, geometry, land, land_on,
    lifecycle::{edit, filter_request, land_filter},
    open, press, read, revision, saved_width, setting, shown, toolbar, Kind, View, DIVIDER_WIDTH,
    LIST_MIN_WIDTH, PREVIEW_MIN_WIDTH,
};
use crate::state::Shell;
use flea::jsondoc::Json;
use gpui::{point, px, size, Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

fn switch(shell: &Entity<Shell>, cx: &mut VisualTestContext, view: View) {
    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(view, window, cx)));
    draw(cx);
    assert_eq!(shell.read_with(cx, |shell, _| shell.view), view);
}

fn columns(shell: &Entity<Shell>, cx: &VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.drawn_view, Some(View::Grid));
        host.input.frame.as_ref().unwrap().columns
    })
}

#[gpui::test]
fn grid_preview_key_and_toolbar_persist_only_the_active_views_flag(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"grid","preview":{"column":false}"#);
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    assert_eq!(setting(&shell, &cx, "grid"), Json::Bool(false));
    assert_eq!(enabled(&shell, &cx), (false, false));
    assert!(geometry(&shell, &mut cx).list_preview.is_none());
    assert!(!read(&shell, &mut cx, "chromeButtonCentre", &["eye"]).is_empty());

    cx.simulate_keystrokes("alt-p");
    draw(&mut cx);
    assert!(geometry(&shell, &mut cx).list_preview.is_some());
    assert!(cx.debug_bounds("list-preview-folder").is_some());
    assert_eq!(setting(&shell, &cx, "grid"), Json::Bool(true));
    assert_eq!(enabled(&shell, &cx), (false, false));

    switch(&shell, &mut cx, View::List);
    assert!(geometry(&shell, &mut cx).list_preview.is_none());
    toolbar(&shell, &mut cx);
    assert!(geometry(&shell, &mut cx).list_preview.is_some());
    switch(&shell, &mut cx, View::Grid);
    assert!(geometry(&shell, &mut cx).list_preview.is_some());
    toolbar(&shell, &mut cx);
    assert!(geometry(&shell, &mut cx).list_preview.is_none());
    assert_eq!(setting(&shell, &cx, "grid"), Json::Bool(false));
    assert_eq!(enabled(&shell, &cx), (true, false));
    toolbar(&shell, &mut cx);
    assert!(geometry(&shell, &mut cx).list_preview.is_some());

    switch(&shell, &mut cx, View::Columns);
    assert!(geometry(&shell, &mut cx).list_preview.is_none());
    assert!(!shell.read_with(&cx, |shell, cx| {
        shell.selection_preview(0).unwrap().read(cx).visible
    }));
    toolbar(&shell, &mut cx);
    assert_eq!(enabled(&shell, &cx), (true, true));

    cx.update(|window, cx| shell.update(cx, |shell, cx| shell.set_view(View::Dual, window, cx)));
    let right = shell.read_with(&cx, |shell, _| shell.launch.paths[1].clone());
    land_on(&shell, &mut cx, 1, &right, vec![folder("other")], 1, 2);
    assert_eq!(shell.read_with(&cx, |shell, _| shell.view), View::Dual);
    assert!(geometry(&shell, &mut cx).list_preview.is_none());
    assert!(read(&shell, &mut cx, "chromeButtonCentre", &["eye"]).is_empty());
    cx.simulate_keystrokes("alt-p");
    assert_eq!(enabled(&shell, &cx), (true, true));
    assert_eq!(setting(&shell, &cx, "grid"), Json::Bool(true));
    switch(&shell, &mut cx, View::Grid);
    assert!(geometry(&shell, &mut cx).list_preview.is_some());
    assert!(cx.debug_bounds("list-preview-folder").is_some());
}

#[gpui::test]
fn grid_preview_reflows_columns_and_shares_width_reset_and_cancel(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, r#""view":"grid","preview":{"list":true,"width":44}"#);
    land(
        &shell,
        &mut cx,
        "/files",
        (0..20).map(|i| folder(&format!("folder-{i:02}"))).collect(),
        1,
    );
    cx.simulate_resize(size(px(1400.), px(700.)));
    draw(&mut cx);
    let full = columns(&shell, &cx);
    toolbar(&shell, &mut cx);
    let split = columns(&shell, &cx);
    assert!(split < full);
    let initial = geometry(&shell, &mut cx);
    let room = initial.status.width - initial.panes[0].x;
    let max = (room - LIST_MIN_WIDTH - DIVIDER_WIDTH).floor();
    let start = cx.debug_bounds("list-preview-divider").unwrap().center();
    let narrow = point(px(initial.status.width - 2.), start.y);
    let wide = point(px(initial.panes[0].x), start.y);
    let rev = revision(&shell, &cx);
    let drag = |cx: &mut VisualTestContext, at| {
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
        draw(cx);
    };

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    drag(&mut cx, narrow);
    assert_eq!(
        geometry(&shell, &mut cx).list_preview.unwrap().width,
        PREVIEW_MIN_WIDTH
    );
    assert!(columns(&shell, &cx) > split);
    drag(&mut cx, wide);
    assert_eq!(geometry(&shell, &mut cx).list_preview.unwrap().width, max);
    assert!(columns(&shell, &cx) < split);
    cx.simulate_keystrokes("escape");
    cx.simulate_mouse_up(wide, MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert_eq!(geometry(&shell, &mut cx).list_preview, initial.list_preview);
    assert_eq!(columns(&shell, &cx), split);
    assert_eq!(revision(&shell, &cx), rev);
    assert_eq!(saved_width(&shell, &cx), 0.);

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    drag(&mut cx, wide);
    switch(&shell, &mut cx, View::List);
    cx.simulate_mouse_up(wide, MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert_eq!(geometry(&shell, &mut cx).list_preview, initial.list_preview);
    assert_eq!(revision(&shell, &cx), rev);
    switch(&shell, &mut cx, View::Grid);

    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    drag(&mut cx, wide);
    cx.simulate_mouse_up(wide, MouseButton::Left, Modifiers::none());
    draw(&mut cx);
    assert_eq!(revision(&shell, &cx), rev + 1);
    assert_eq!(saved_width(&shell, &cx), (100. * max / room).ceil() as f64);
    let saved = geometry(&shell, &mut cx).list_preview;
    switch(&shell, &mut cx, View::List);
    assert_eq!(geometry(&shell, &mut cx).list_preview, saved);
    switch(&shell, &mut cx, View::Grid);

    let at = cx.debug_bounds("list-preview-divider").unwrap().center();
    press(
        &mut cx,
        &format!("{} {}", f32::from(at.x), f32::from(at.y)),
        2,
    );
    draw(&mut cx);
    assert_eq!(saved_width(&shell, &cx), 0.);
    assert_eq!(geometry(&shell, &mut cx).list_preview, initial.list_preview);
    assert_eq!(columns(&shell, &cx), split);
    assert_eq!(setting(&shell, &cx, "width").as_f64(), Some(44.));
    toolbar(&shell, &mut cx);
    assert_eq!(columns(&shell, &cx), full);
}

#[gpui::test]
fn grid_preview_folder_focus_returns_to_grid_on_keys_and_empty_listing(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(
        cx,
        r#""view":"grid","preview":{"grid":true,"loadOn":"manual"}"#,
    );
    land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
    let split = geometry(&shell, &mut cx).list_preview;
    assert_eq!(shown(&shell, &cx).0, Kind::Folder);
    let state = flea::jsondoc::parse(&read(&shell, &mut cx, "previewSelectionState", &[])).unwrap();
    assert_eq!(state.get("inlineVisible"), Some(&Json::Bool(true)));
    assert_eq!(
        state.get("path").and_then(Json::as_str),
        Some("/files/photos")
    );
    assert!(cx.debug_bounds("list-preview-folder").is_some());

    let listing_focus = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| shell.read(cx).focus.is_focused(window))
    };
    let preview_focus = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            shell
                .read(cx)
                .selection_preview(0)
                .unwrap()
                .read(cx)
                .focus
                .is_focused(window)
        })
    };
    cx.simulate_keystrokes("ctrl-tab");
    assert!(preview_focus(&mut cx));
    cx.simulate_keystrokes("ctrl-tab");
    assert!(listing_focus(&mut cx));
    cx.simulate_keystrokes("ctrl-tab");
    assert!(preview_focus(&mut cx));
    cx.simulate_keystrokes("escape");
    assert!(listing_focus(&mut cx));

    cx.simulate_keystrokes("ctrl-tab");
    assert!(preview_focus(&mut cx));
    land(&shell, &mut cx, "/files", vec![], 2);
    assert!(listing_focus(&mut cx));
    assert!(cx.debug_bounds("list-preview-empty").is_some());
    assert!(cx.debug_bounds("list-preview-divider").is_some());
    assert_eq!(geometry(&shell, &mut cx).list_preview, split);
    cx.simulate_keystrokes("ctrl-tab");
    assert!(listing_focus(&mut cx));
}

#[gpui::test]
fn zero_match_filter_keeps_inline_visible_for_list_and_grid(cx: &mut TestAppContext) {
    for (view, key) in [("list", "list"), ("grid", "grid")] {
        let settings = format!(r#""view":"{view}","preview":{{"{key}":true}}"#);
        let (shell, mut cx) = open(cx, &settings);
        land(&shell, &mut cx, "/files", vec![folder("photos")], 1);
        let divider = cx.debug_bounds("list-preview-divider").unwrap();
        let request = filter_request(&shell, &mut cx, "zzz");
        land_filter(&shell, &mut cx, "zzz", "", request);
        assert!(cx.debug_bounds("list-preview-empty").is_some(), "{view}");
        assert_eq!(cx.debug_bounds("list-preview-divider"), Some(divider));

        let ipc = |cx: &mut VisualTestContext| {
            flea::jsondoc::parse(&read(&shell, cx, "previewSelectionState", &[])).unwrap()
        };
        let empty = ipc(&mut cx);
        assert_eq!(
            empty.get("inlineVisible"),
            Some(&Json::Bool(true)),
            "{view}"
        );
        assert_eq!(
            empty.get("index").and_then(Json::as_f64),
            Some(-1.),
            "{view}"
        );
        assert_eq!(empty.get("path").and_then(Json::as_str), Some(""), "{view}");
        assert_eq!(
            empty.get("pending").and_then(Json::as_f64),
            Some(0.),
            "{view}"
        );
        assert_eq!(empty.get("focused"), Some(&Json::Bool(false)), "{view}");

        edit(&shell, &mut cx, |shell, _, cx| {
            shell.filter_update(
                0,
                |filter, pane| {
                    filter.close(pane);
                    None
                },
                cx,
            );
        });
        draw(&mut cx);
        assert_eq!(shown(&shell, &cx).1, "photos", "{view}");
        assert_eq!(ipc(&mut cx).get("inlineVisible"), Some(&Json::Bool(true)));

        toolbar(&shell, &mut cx);
        assert_eq!(ipc(&mut cx).get("inlineVisible"), Some(&Json::Bool(false)));
        toolbar(&shell, &mut cx);
        assert_eq!(ipc(&mut cx).get("inlineVisible"), Some(&Json::Bool(true)));

        cx.simulate_resize(size(px(400.), px(700.)));
        draw(&mut cx);
        assert_eq!(ipc(&mut cx).get("inlineVisible"), Some(&Json::Bool(false)));
    }
}
