//! File-picker List header must not register ResizeLeftRight hitboxes while keeping title sort taps.
use super::{answer, fixture, title, Column, Fixture};
use flea::jsondoc::{parse, Json};
use gpui::{point, px, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};

fn cursor_style(cx: &VisualTestContext) -> Option<String> {
    let want = cx.window_handle().window_id().as_u64();
    let raw = cx.read(|app| app.debug_state().to_string());
    let doc = parse(&raw).expect("valid debug_state JSON");
    let windows = doc
        .get("windows")
        .and_then(Json::as_array)
        .expect("debug_state has windows array");
    let window = windows
        .iter()
        .find(|window| {
            window
                .get("id")
                .and_then(Json::as_f64)
                .is_some_and(|id| id as u64 == want)
        })
        .expect("debug_state contains mounted window");
    match window
        .get("cursor_style")
        .expect("window has cursor_style key")
    {
        Json::Str(name) => Some(name.clone()),
        Json::Null => None,
        other => panic!("unexpected cursor_style JSON value: {other:?}"),
    }
}

fn column_edge(f: &mut Fixture, column: Column) -> Point<Pixels> {
    f.cx.run_until_parked_with_frame();
    f.cx.update(|_, cx| {
        let state = f.picker.read(cx).browse.listing.read(cx).drawn();
        let header = &state.header.drawn;
        assert!(header.frames > 0, "picker HeaderElement must be painted");
        assert!(
            state.view.picker.is_some(),
            "mounted Picker listing must set view.picker"
        );
        let cell = header.layout.cell(column).expect("drawn picker column");
        point(header.bounds.left() + px(cell.x), header.bounds.center().y)
    })
}

fn hover(f: &mut Fixture, at: Point<Pixels>) {
    f.cx.simulate_mouse_move(at, None, Modifiers::none());
    f.cx.run_until_parked_with_frame();
    f.cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
}

fn header_hot(f: &mut Fixture) -> Option<Column> {
    f.cx.update(|_, cx| f.picker.read(cx).browse.listing.read(cx).drawn().header.hot)
}

#[gpui::test]
fn picker_header_dividers_omit_resize_cursor_and_keep_title_sorting(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d/sub"}"#, None);
    f.cx.simulate_resize(gpui::size(px(1100.), px(700.)));
    answer(&mut f, 1);

    for (column, label) in [(Column::Size, "Size"), (Column::Date, "Date")] {
        let edge = column_edge(&mut f, column);
        for offset in [0., -4.] {
            hover(&mut f, edge + point(px(offset), px(0.)));
            assert_eq!(
                cursor_style(&f.cx),
                None,
                "file-picker {label} divider edge (dx={offset}) must keep default cursor (not ResizeLeftRight)"
            );
            assert_eq!(
                header_hot(&mut f),
                None,
                "file-picker {label} divider edge (dx={offset}) must not light header.hot"
            );
        }
    }

    // Header title click sorting still works cleanly in the file picker.
    let from = f.listing.sent().len();
    let size_title = title(&mut f, Some(Column::Size));
    f.cx.simulate_click(size_title, Modifiers::none());
    f.cx.run_until_parked();
    assert!(
        f.listing.sent()[from..]
            .iter()
            .any(|line| line.contains(r#""by":"size","desc":true"#)),
        "clicking picker Size title still sorts descending"
    );
    let order = f.update(|picker, cx| picker.browse.listing.read(cx).drawn().view.order);
    assert_eq!((order.key, order.desc), ("size", true));

    answer(&mut f, 2);
    let from = f.listing.sent().len();
    let date_title = title(&mut f, Some(Column::Date));
    f.cx.simulate_mouse_down(date_title, MouseButton::Left, Modifiers::none());
    f.cx.simulate_mouse_up(date_title, MouseButton::Left, Modifiers::none());
    f.cx.run_until_parked();
    assert!(
        f.listing.sent()[from..]
            .iter()
            .any(|line| line.contains(r#""by":"mtime","desc":true"#)),
        "clicking picker Modified title still sorts descending"
    );
    let order = f.update(|picker, cx| picker.browse.listing.read(cx).drawn().view.order);
    assert_eq!((order.key, order.desc), ("mtime", true));
}
