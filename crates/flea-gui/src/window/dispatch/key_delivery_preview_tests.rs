//! keyDeliveryState's preview field reads the Columns preview column the production Shell draws and focuses.
use super::previewtypes_tests::{answer, ask, field, file, local, meta, open, pump};
use crate::window::u07_tests::read;
use flea::jsondoc::{self, Json};
use gpui::{px, size, Bounds, Hsla, Pixels, TestAppContext, VisualTestContext};

fn delivery(shell: &gpui::Entity<crate::state::Shell>, cx: &mut gpui::VisualTestContext) -> Json {
    jsondoc::parse(&read(shell, cx, "keyDeliveryState", &[])).expect("keyDeliveryState is JSON")
}

#[gpui::test]
fn key_delivery_state_reads_the_drawn_and_focused_column_preview(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    let rows = vec![file("main.rs", "text-x-rust", "Rust source code", 0o100644)];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    let lines = local(&shell, &mut cx, "/files");
    let code = ask(&lines, "code").to_owned();
    meta(&shell, &mut cx, &lines, r#","lines":1"#);
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{},"slot":"column","state":"styled","first":{},"total":1,"lines":[[5,"fn",0," main()"]]}}"#,
            field(&code, "token"),
            field(&code, "first")
        ),
    );
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewColumnState", &[]), "code");
    let drawn = delivery(&shell, &mut cx);
    assert_eq!(
        drawn.get("preview").unwrap(),
        &jsondoc::parse(r#"{"index":0,"focused":false}"#).unwrap()
    );
    assert_eq!(drawn.get("listFocus").unwrap(), &Json::Bool(true));
    cx.simulate_keystrokes("ctrl-tab");
    pump(&mut cx);
    let focused = delivery(&shell, &mut cx);
    assert_eq!(
        focused.get("preview").unwrap(),
        &jsondoc::parse(r#"{"index":0,"focused":true}"#).unwrap()
    );
    assert_eq!(
        focused.get("activeFocusItem").unwrap(),
        &Json::Str("SelectionPreview".into())
    );
    assert_eq!(
        focused.get("paneFocus").unwrap(),
        &Json::Bool(true),
        "the column preview is inside the pane"
    );
    assert_eq!(focused.get("listFocus").unwrap(), &Json::Bool(false));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

fn frame(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Hsla) {
    let bounds = cx.debug_bounds("column-preview-frame").unwrap();
    let ink = cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let border = quads
            .iter()
            .find(|q| q.bounds == bounds.scale(scale) && q.border_widths.top.0 > 0.)
            .expect("the mounted preview painted a frame");
        assert_eq!(border.border_widths.top.0, scale);
        quads
            .iter()
            .find(|q| {
                (q.bounds.left().0 - border.bounds.left().0).abs() <= scale
                    && q.bounds.size.width.0 == crate::controls::EDGE * scale
                    && (q.bounds.size.height.0 - border.bounds.size.height.0).abs() <= 2. * scale
            })
            .and_then(|q| q.background.as_solid())
            .unwrap_or(border.border_color)
    });
    (bounds, ink)
}

#[gpui::test]
fn preview_focus_paints_one_edge_through_paging_resize_and_return(cx: &mut TestAppContext) {
    use crate::palette::Theme;
    use crate::window::selection_preview::{docs::Doc, Mounted};

    let (shell, mut cx) = open(cx, "/files");
    let theme = Theme::from_text(
        "background='#1a1b26'\ndark_background='#13141c'\nforeground='#a9b1d6'\naccent='#7aa2f7'",
    );
    cx.update(|_, cx| cx.set_global(theme));
    cx.simulate_resize(size(px(1280.), px(800.)));
    let row = file("Design review.txt", "text-plain", "Plain text", 0o100644);
    super::test_shell::land(&shell, &mut cx, "/files", vec![row], 1);
    let lines = local(&shell, &mut cx, "/files");
    let token = field(ask(&lines, "code"), "token");
    meta(&shell, &mut cx, &lines, r#","lines":56"#);
    let body = (1..=56)
        .map(|n| format!(r#"[0,"{n:02}  Review spacing, alignment and typography at different widths. Check the next paragraph."]"#))
        .collect::<Vec<_>>()
        .join(",");
    answer(
        &shell,
        &mut cx,
        &format!(
            r#"{{"t":"code","token":{token},"slot":"column","state":"plain","first":1,"total":56,"lines":[{body}]}}"#
        ),
    );
    pump(&mut cx);
    let code = shell.read_with(&cx, |shell, cx| {
        let preview = shell.selection_preview(0).unwrap().read(cx);
        let Mounted::Doc(Doc::Code(code)) = &preview.drawn.as_ref().unwrap().mounted else {
            panic!("the wrapped document mounted")
        };
        code.clone()
    });
    let initial = frame(&mut cx);
    assert_eq!(initial.1, theme.muted_frame);
    let viewport = code.read_with(&cx, |view, _| view.frame);
    cx.simulate_keystrokes("ctrl-tab");
    pump(&mut cx);
    let focused = frame(&mut cx);
    assert_eq!(
        focused,
        (
            initial.0,
            crate::controls::Colors::for_theme(theme, theme.background, theme.foreground).focus
        )
    );
    assert_ne!(initial.1, focused.1);
    assert!(crate::theme_gate::contrast::contrast(focused.1, theme.background) >= 3.);
    assert_eq!(code.read_with(&cx, |view, _| view.frame), viewport);
    cx.simulate_keystrokes("ctrl-d");
    pump(&mut cx);
    let anchor = code.read_with(&cx, |view, _| view.top);
    assert!(anchor > 0);
    assert_eq!(frame(&mut cx), focused);
    for (width, height) in [(900., 700.), (1280., 800.)] {
        cx.simulate_resize(size(px(width), px(height)));
        pump(&mut cx);
        let (bounds, ink) = frame(&mut cx);
        assert_eq!(ink, focused.1);
        let state = jsondoc::parse(&read(&shell, &mut cx, "previewTextState", &["true"])).unwrap();
        code.read_with(&cx, |view, _| {
            assert!(view.wrap);
            assert_eq!(view.top, anchor);
            assert_eq!(
                state.get("height"),
                Some(&Json::Num(view.frame.1.to_string()))
            );
            assert!(view.frame.0 > 0. && px(view.frame.0) <= bounds.size.width);
            assert!(view.frame.1 > 0. && px(view.frame.1) <= bounds.size.height);
        });
    }
    assert_eq!(frame(&mut cx), focused);
    cx.simulate_keystrokes("ctrl-tab");
    pump(&mut cx);
    assert_eq!(frame(&mut cx), initial);
    assert_eq!(code.read_with(&cx, |view, _| view.top), anchor);
    assert_eq!(
        delivery(&shell, &mut cx).get("listFocus"),
        Some(&Json::Bool(true))
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[test]
fn columns_preview_toggle_keeps_the_blank_child_outside_the_file_hit_area() {
    use crate::{columns::geometry::Slot, window::columns_tests::host};

    let mut app = crate::list::bench::real_cx();
    let (shell, mut cx) =
        super::previewtypes_tests::open_with_preview(&mut app, "/files", Some(20.), "manual");
    cx.simulate_resize(size(px(900.), px(700.)));
    let name = "Design review.txt";
    let rows = vec![
        file(name, "text-plain", "Plain text", 0o100644),
        file("Notes.txt", "text-plain", "Plain text", 0o100644),
        host::row("Reports", true),
    ];
    super::test_shell::land(&shell, &mut cx, "/files", rows, 1);
    local(&shell, &mut cx, "/files");
    let active = |cx: &VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
            let paint = columns.painters.get(Slot::Active).unwrap().borrow();
            let drawn = paint.drawn.as_ref().unwrap();
            (drawn.bounds, drawn.row_height, paint.drawn_label(0))
        })
    };
    let split = active(&cx);
    let preview = cx.debug_bounds("column-preview").unwrap();
    let child = read(&shell, &mut cx, "columnTrackRect", &["child"]);
    assert!(!child.is_empty());
    cx.simulate_keystrokes("alt-p");
    pump(&mut cx);
    assert_eq!(active(&cx), split);
    assert!(cx.debug_bounds("column-preview").is_none());
    assert_eq!(read(&shell, &mut cx, "columnTrackRect", &["child"]), child);
    assert_eq!(
        delivery(&shell, &mut cx).get("listFocus"),
        Some(&Json::Bool(true))
    );
    let blank = gpui::point(preview.center().x, split.0.top() + px(1.5 * split.1));
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(
            host.input.hit(blank),
            None,
            "the blank Child is outside the Active hit area"
        );
    });
    let at = gpui::point(split.0.center().x, blank.y);
    cx.simulate_mouse_move(at, None, gpui::Modifiers::none());
    cx.simulate_mouse_down(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(at, gpui::MouseButton::Left, gpui::Modifiers::none());
    pump(&mut cx);
    assert_eq!(read(&shell, &mut cx, "cursor", &[]), "1");
    assert_eq!(active(&cx).0, split.0);
    cx.simulate_keystrokes("down");
    pump(&mut cx);
    shell.update_in(&mut cx, host::settle);
    pump(&mut cx);
    assert_eq!(active(&cx).0, split.0);
    assert_eq!(read(&shell, &mut cx, "columnNames", &["child"]), "x");
    cx.simulate_keystrokes("up");
    pump(&mut cx);
    assert_eq!(active(&cx).0, split.0);
    cx.simulate_keystrokes("alt-p");
    pump(&mut cx);
    assert_eq!(active(&cx), split);
    assert_eq!(cx.debug_bounds("column-preview"), Some(preview));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
