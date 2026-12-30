//! The Columns page: a column moves by its grip or by Shift+J and Shift+K, and the cursor and a held grip stay on it.
use super::{
    panel::{Panel, Press},
    scroll_tests::{draw, inside, scroll, stroke, RAW_PER_PLATFORM_PX, TOUCH_GAIN},
    seams::{MemoryStore, Request},
    tests::panel,
    SettingsView,
};
use flea::jsondoc::{parse, Json};
use futures_lite::{
    future::{block_on, poll_once},
    StreamExt as _,
};
use gpui::{
    point, px, size, Context, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, Window,
};

const SHIPPED: [&str; 5] = ["mode", "size", "date", "created", "kind"];

fn columns_page() -> Panel {
    let mut panel = panel(r#"{"columns":["name","size","date"]}"#);
    panel.show_section("columns");
    panel
}

fn at(panel: &Panel, id: &str) -> usize {
    panel.rows.iter().position(|row| row.id == id).unwrap()
}

fn listed(panel: &Panel) -> Vec<&str> {
    let ids = panel.rows.iter().map(|row| row.id.as_str());
    ids.filter_map(|id| id.strip_prefix("column:")).collect()
}

fn stored(panel: &Panel) -> Option<Vec<&str>> {
    let order = panel.document().get("columnOrder")?.as_array()?;
    Some(order.iter().filter_map(Json::as_str).collect())
}

#[test]
fn shift_j_and_shift_k_move_the_column_under_the_cursor() {
    let mut panel = columns_page();
    panel.cursor = at(&panel, "column:size");
    // A layout or a synthetic press can hand over the unshifted letter, or none, as the text.
    for text in ["J", "j", ""] {
        panel.key("j", text, true);
        assert_eq!(panel.rows[panel.cursor].id, "column:size", "{text:?}");
    }
    let moved = ["mode", "date", "created", "kind", "size"];
    assert_eq!(listed(&panel), moved);
    assert_eq!(stored(&panel).unwrap(), moved);
    let before = panel.generation;
    panel.key("j", "J", true);
    assert_eq!(panel.generation, before, "the last column moves no lower");
    for _ in 0..3 {
        panel.key("k", "K", true);
    }
    assert_eq!(listed(&panel), SHIPPED);
    panel.key("k", "k", false);
    assert_eq!(panel.rows[panel.cursor].id, "column:mode", "plain k walks");
    assert_eq!(listed(&panel), SHIPPED);
}

#[test]
fn a_switch_keeps_every_column_in_its_place_and_the_name_never_moves() {
    let mut panel = columns_page();
    panel.cursor = at(&panel, "column:size");
    panel.key("space", " ", false);
    panel.key("space", " ", false);
    assert_eq!(listed(&panel), SHIPPED);
    assert_eq!(stored(&panel), None, "a switch writes no order");
    assert_eq!(panel.rows[panel.cursor].id, "column:size");
    panel.press(1, Press::Drag(2));
    assert_eq!(stored(&panel), None);
}

#[test]
fn a_held_grip_stays_with_its_column_when_the_rows_reorder() {
    let mut panel = columns_page();
    panel.cursor = at(&panel, "column:size");
    panel.grip = Some((panel.cursor, 40.));
    panel.key("j", "J", true);
    let (index, from) = panel.grip.expect("the grip is still held");
    assert_eq!((panel.rows[index].id.as_str(), from), ("column:size", 40.));
    panel.press(index, Press::Drag(-1));
    assert_eq!(listed(&panel), SHIPPED);
    // Another page's rows hold no such column, so the grip lets go.
    panel.grip = Some((index, 40.));
    panel.section = "view";
    panel.rebuild();
    assert_eq!(panel.grip, None);
}

fn grip(cx: &mut VisualTestContext, view: &gpui::Entity<SettingsView>, id: &str) -> Point<Pixels> {
    row_grip(cx, view, &format!("column:{id}"))
}

fn row_grip(
    cx: &mut VisualTestContext,
    view: &gpui::Entity<SettingsView>,
    row: &str,
) -> Point<Pixels> {
    draw(cx);
    let key = format!("{row}:drag");
    view.read_with(cx, |view, _| view.probe.bounds(&key).expect(&key).center())
}

#[gpui::test]
fn a_dragged_grip_drops_its_column_on_the_row_under_the_pointer(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        let view = SettingsView::new(columns_page(), cx);
        window.activate_window();
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    let none = Modifiers::none();
    let mut drag = |from: &str, to: &str, off: Point<Pixels>| {
        let (from, to) = (grip(&mut cx, &view, from), grip(&mut cx, &view, to) + off);
        cx.simulate_mouse_down(from, MouseButton::Left, none);
        cx.simulate_mouse_move(to, Some(MouseButton::Left), none);
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        view.read_with(&cx, |view, _| {
            assert_eq!(view.panel.grip, None);
            let shown = view.panel.document().get("columns").unwrap();
            assert_eq!(
                shown.as_array().unwrap().len(),
                3,
                "a grip never switches its row"
            );
            listed(&view.panel).join(",")
        })
    };
    let still = point(px(0.), px(0.));
    assert_eq!(drag("size", "size", still), "mode,size,date,created,kind");
    assert_eq!(drag("mode", "date", still), "size,date,mode,created,kind");
    // The pointer may leave the row sideways or run past either end of the page.
    let aside = point(px(-200.), px(6.));
    assert_eq!(drag("kind", "date", aside), "size,kind,date,mode,created");
    let above = point(px(0.), px(-150.));
    assert_eq!(drag("mode", "size", above), "mode,size,kind,date,created");
    let below = point(px(0.), px(250.));
    assert_eq!(
        drag("size", "created", below),
        "mode,kind,date,created,size"
    );
}

#[gpui::test]
fn every_column_row_draws_one_grip_beside_its_box(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(columns_page(), cx));
    cx.simulate_resize(size(px(1100.), px(700.)));
    let grips = SHIPPED.map(|id| grip(&mut cx, &view, id));
    assert!(
        grips.iter().all(|at| at.x == grips[0].x),
        "one straight line of grips"
    );
    view.read_with(&cx, |view, _| {
        for (id, at) in SHIPPED.iter().zip(grips) {
            let row = view.probe.bounds(&format!("row:column:{id}")).unwrap();
            assert_eq!(at.y, row.center().y, "{id}");
            assert!(row.contains(&at), "{id}");
        }
    });
}

// Presses `from`'s grip, scrolls the pane one row down with the button held, and lets go on `to` where it is drawn then.
fn drag_across_a_scroll(
    cx: &mut VisualTestContext,
    view: &gpui::Entity<SettingsView>,
    from: &str,
    next: &str,
    to: &str,
) {
    let none = Modifiers::none();
    let start = row_grip(cx, view, from);
    let row = f32::from(row_grip(cx, view, next).y - start.y);
    let before = scroll(view, cx);
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    let over = inside(view, cx);
    stroke(cx, over, &[-row / TOUCH_GAIN / RAW_PER_PLATFORM_PX]);
    draw(cx);
    let travelled = scroll(view, cx) - before;
    assert!(
        (travelled - row).abs() < 0.1,
        "the pane scrolled one row under the held grip: {travelled} of {row}"
    );
    let end = row_grip(cx, view, to);
    cx.simulate_mouse_move(end, Some(MouseButton::Left), none);
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    view.read_with(cx, |view, _| assert_eq!(view.panel.grip, None));
}

#[gpui::test]
fn a_grip_held_across_a_scroll_drops_its_column_under_the_pointer(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(columns_page(), cx));
    cx.simulate_resize(size(px(1100.), px(260.)));
    drag_across_a_scroll(&mut cx, &view, "column:mode", "column:size", "column:date");
    view.read_with(&cx, |view, _| {
        let moved = ["size", "date", "mode", "created", "kind"];
        assert_eq!(stored(&view.panel).unwrap(), moved);
        assert_eq!(listed(&view.panel), moved);
        let shown = view.panel.document().get("columns").unwrap();
        let shown = shown.as_array().unwrap().iter().filter_map(Json::as_str);
        assert_eq!(shown.collect::<Vec<_>>(), ["name", "size", "date"]);
    });
}

#[gpui::test]
fn a_grip_held_across_a_scroll_drops_its_favourite_under_the_pointer(cx: &mut TestAppContext) {
    let rows: Vec<String> = (0..8)
        .map(|at| format!(r#"{{"label":"F{at}","path":"/f{at}"}}"#))
        .collect();
    let document = format!(r#"{{"places":{{"favourites":[{}]}}}}"#, rows.join(","));
    let mut places = panel(&document);
    places.show_section("places");
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(places, cx));
    cx.simulate_resize(size(px(1100.), px(260.)));
    let mut sent = cx.events::<Request, _>(&view);
    drag_across_a_scroll(&mut cx, &view, "favourite:0", "favourite:1", "favourite:2");
    assert_eq!(
        block_on(poll_once(sent.next())).flatten(),
        Some(Request::MoveFavourite { from: 0, to: 2 })
    );
}

#[gpui::test]
fn a_grip_drops_under_the_pointer_after_its_column_moved_or_the_window_shrank(
    cx: &mut TestAppContext,
) {
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(columns_page(), cx));
    let none = Modifiers::none();
    cx.simulate_resize(size(px(1100.), px(700.)));
    let start = grip(&mut cx, &view, "mode");
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    // The held column moves two rows down, as another window's write moves it.
    view.update(&mut cx, |view, cx| {
        let index = at(&view.panel, "column:mode");
        view.panel.press(index, Press::Drag(2));
        cx.notify();
    });
    let end = grip(&mut cx, &view, "created");
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    view.read_with(&cx, |view, _| {
        let moved = ["size", "date", "created", "mode", "kind"];
        assert_eq!(stored(&view.panel).unwrap(), moved);
    });
    let start = grip(&mut cx, &view, "size");
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    // A shorter window centers its card elsewhere, so every row is drawn at another height.
    cx.simulate_resize(size(px(1100.), px(500.)));
    let end = grip(&mut cx, &view, "date");
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    view.read_with(&cx, |view, _| {
        let moved = ["date", "size", "created", "mode", "kind"];
        assert_eq!(stored(&view.panel).unwrap(), moved);
    });
}

#[test]
fn a_grip_lets_go_when_a_search_covers_its_rows() {
    let mut panel = columns_page();
    panel.grip = Some((at(&panel, "column:size"), 0.));
    panel.key("/", "/", false);
    assert_eq!(panel.grip, None);
}

// Opens an empty search, holds `from`'s grip, types a query with no hits and lets go where `to` was drawn.
fn drag_into_a_search(
    cx: &mut VisualTestContext,
    view: &gpui::Entity<SettingsView>,
    from: &str,
    to: &str,
) {
    let none = Modifiers::none();
    cx.simulate_resize(size(px(1100.), px(700.)));
    draw(cx);
    cx.simulate_keystrokes("/");
    let (start, end) = (row_grip(cx, view, from), row_grip(cx, view, to));
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    view.read_with(cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some(""));
        assert!(view.panel.grip.is_some(), "an empty search covers no row");
    });
    cx.simulate_keystrokes("z q z q");
    draw(cx);
    view.read_with(cx, |view, _| {
        assert_eq!(view.panel.query.as_deref(), Some("zqzq"));
        assert_eq!(view.panel.grip, None, "results cover the held row");
    });
    cx.simulate_mouse_move(end, Some(MouseButton::Left), none);
    cx.simulate_mouse_up(end, MouseButton::Left, none);
}

fn focused(panel: Panel, window: &mut Window, cx: &mut Context<SettingsView>) -> SettingsView {
    let view = SettingsView::new(panel, cx);
    window.activate_window();
    window.focus(&view.focus, cx);
    view
}

#[gpui::test]
fn a_query_typed_under_a_held_grip_moves_no_hidden_column(cx: &mut TestAppContext) {
    let (view, mut cx) = cx.add_window_view(|window, cx| focused(columns_page(), window, cx));
    drag_into_a_search(&mut cx, &view, "column:mode", "column:date");
    view.read_with(&cx, |view, _| {
        assert_eq!(stored(&view.panel), None);
        assert_eq!(listed(&view.panel), SHIPPED);
    });
}

fn favourites(paths: &[&str]) -> String {
    let rows = paths
        .iter()
        .map(|path| format!(r#"{{"label":"F","path":"{path}"}}"#));
    let rows = rows.collect::<Vec<_>>().join(",");
    format!(r#"{{"places":{{"favourites":[{rows}]}}}}"#)
}

fn places_page(paths: &[&str]) -> Panel {
    let mut panel = panel(&favourites(paths));
    panel.show_section("places");
    panel
}

#[gpui::test]
fn a_query_typed_under_a_held_grip_moves_no_hidden_favourite(cx: &mut TestAppContext) {
    let places = places_page(&["/a", "/b", "/c"]);
    let (view, mut cx) = cx.add_window_view(|window, cx| focused(places, window, cx));
    let mut sent = cx.events::<Request, _>(&view);
    drag_into_a_search(&mut cx, &view, "favourite:0", "favourite:2");
    assert_eq!(block_on(poll_once(sent.next())).flatten(), None);
}

// Holds the first of `before` a little below its middle, stores `after`, and lets go as far below the last row's middle.
fn drag_across_a_write(
    cx: &mut TestAppContext,
    before: &[&str],
    after: &[&str],
) -> (Option<usize>, Option<Request>) {
    let places = places_page(before);
    let (view, mut cx) = cx.add_window_view(|_, cx| SettingsView::new(places, cx));
    cx.simulate_resize(size(px(1100.), px(700.)));
    let mut sent = cx.events::<Request, _>(&view);
    let (none, off) = (Modifiers::none(), point(px(0.), px(6.)));
    let start = row_grip(&mut cx, &view, "favourite:0") + off;
    cx.simulate_mouse_down(start, MouseButton::Left, none);
    view.update(&mut cx, |view, cx| {
        assert!(view.panel.grip.is_some());
        let store = MemoryStore::new(parse(&favourites(after)).unwrap());
        view.panel.replace_store(Box::new(store));
        cx.notify();
    });
    let held = view.read_with(&cx, |view, _| {
        let (index, _) = view.panel.grip?;
        view.panel.rows[index].favourite
    });
    let last = format!("favourite:{}", after.len() - 1);
    let end = row_grip(&mut cx, &view, &last) + off;
    cx.simulate_mouse_up(end, MouseButton::Left, none);
    (held, block_on(poll_once(sent.next())).flatten())
}

#[gpui::test]
fn a_held_favourite_is_followed_by_its_path_to_another_slot(cx: &mut TestAppContext) {
    let moved = drag_across_a_write(cx, &["/a", "/b", "/c"], &["/b", "/a", "/c"]);
    let request = Request::MoveFavourite { from: 1, to: 2 };
    assert_eq!(moved, (Some(1), Some(request)));
}

#[gpui::test]
fn a_held_favourite_that_left_or_has_a_twin_lets_go(cx: &mut TestAppContext) {
    let before = ["/a", "/b", "/c"];
    let removed = drag_across_a_write(cx, &before, &["/b", "/c"]);
    assert_eq!(removed, (None, None), "removed");
    let twin = drag_across_a_write(cx, &before, &["/a", "/b", "/a", "/c"]);
    assert_eq!(twin, (None, None), "two rows hold the path now");
    let either = drag_across_a_write(cx, &["/a", "/a", "/b"], &["/a", "/b"]);
    assert_eq!(either, (None, None), "the one that stayed may be the other");
}
