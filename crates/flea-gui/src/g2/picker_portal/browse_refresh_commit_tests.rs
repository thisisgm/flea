use super::*;

pub(super) fn set_grid(f: &mut Fixture) {
    f.cx.simulate_resize(gpui::size(px(390.), px(650.)));
    keys(f, "ctrl-3");
    f.update(|picker, cx| {
        picker.browse.listing.update(cx, |view, _| {
            view.set_thumbnail(crate::grid::geometry::ThumbSize::named("largest"));
        });
    });
    super::super::super::super::ey313_tests::draw(f);
    f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        assert_eq!(view.view_mode(), "grid");
        assert_eq!(
            view.grid_view().layout(crate::grid::Shown::All(50)).columns,
            1
        );
    });
}

fn filter_frame(f: &mut Fixture) -> (String, Vec<String>, String) {
    f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let held = view.listing().held();
        let shown: Vec<_> = view
            .shown()
            .map_or_else(|| (0..held.total).collect(), |rows| rows.to_vec());
        (
            picker.find.strip.borrow().text.summary.to_string(),
            shown
                .iter()
                .filter_map(|&row| held.row(row).map(|row| row.name.clone()))
                .collect(),
            held.row(view.listing().cursor()).unwrap().name.clone(),
        )
    })
}

fn filter_during_refresh(cx: &mut TestAppContext, grid: bool) {
    let mut names = files();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    f.update(|picker, cx| {
        picker.find_update(|filter, pane| filter.typed("file-4", pane), cx);
        picker.find_update(
            |filter, pane| {
                filter.commit(pane);
                None
            },
            cx,
        );
    });
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":1,"query":"file-4","n":44,"rows":[40,41,42,43],"listing":1}"#
            .into(),
    ));
    f.cx.run_until_parked();
    f.update(|picker, cx| picker.move_cursor(42, cx));
    let before = filter_frame(&mut f);
    assert!(!before.0.is_empty());
    assert_eq!(before.1, names[40..]);
    assert_eq!(before.2, "file-42.txt");

    changed(&mut f);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    assert_eq!(filter_frame(&mut f), before, "frame after listed and rows");
    located(&mut f, "file-42.txt", 43);
    assert_eq!(filter_frame(&mut f), before, "frame after located");
    f.listing.say(Line::Reply(
        r#"{"t":"filtered","id":2,"query":"file-4","n":45,"rows":[41,42,43,44],"listing":2}"#
            .into(),
    ));
    f.cx.run_until_parked();
    let after = filter_frame(&mut f);
    assert_eq!((&after.1, &after.2), (&before.1, &before.2));
    assert_eq!(f.read(|picker| picker.listing.cursor), 43);
}

#[gpui::test]
fn r5_filter_frame_list(cx: &mut TestAppContext) {
    filter_during_refresh(cx, false);
}

#[gpui::test]
fn r5_filter_frame_grid(cx: &mut TestAppContext) {
    filter_during_refresh(cx, true);
}

fn down_during_locate(cx: &mut TestAppContext, grid: bool) {
    let mut names = files();
    let mut f = ready(cx, &names);
    let columns = if grid {
        f.cx.simulate_resize(gpui::size(px(520.), px(550.)));
        keys(&mut f, "ctrl-3");
        super::super::super::super::ey313_tests::draw(&mut f);
        f.update(|picker, cx| {
            let view = picker.browse.listing.read(cx);
            assert_eq!(view.view_mode(), "grid");
            view.grid_view()
                .layout(crate::grid::Shown::All(view.listing().total()))
                .columns
        })
    } else {
        1
    };
    let start = 41 - columns;
    let focused = names[start].clone();
    f.update(|picker, cx| picker.move_cursor(start, cx));
    changed(&mut f);
    names.insert(0, "added.txt".into());
    snapshot(&mut f, &names, 2);
    let pending = filter_frame(&mut f);
    keys(&mut f, "down enter");
    located(&mut f, &focused, (start + 1) as i64);
    if grid {
        located(&mut f, "file-40.txt", 41);
    }
    located(&mut f, "file-41.txt", 42);
    answer_for(&f, "file-41.txt");
    assert_eq!(pending.1, names[1..]);
    assert_eq!(pending.2, focused);
}

#[gpui::test]
fn r5_down_after_listed_list(cx: &mut TestAppContext) {
    down_during_locate(cx, false);
}

#[gpui::test]
fn r5_down_after_listed_grid(cx: &mut TestAppContext) {
    down_during_locate(cx, true);
}

fn cursor_geometry(f: &mut Fixture) -> (f32, f32, f32) {
    f.update(|picker, cx| {
        let view = picker.browse.listing.read(cx);
        let cursor = view.listing().cursor();
        if view.view_mode() == "grid" {
            let grid = view.grid_view();
            let layout = grid.layout(crate::grid::Shown::All(view.listing().total()));
            let cell = layout.cell(view.scroll_y(), cursor);
            (cell.y, cell.height, layout.height)
        } else {
            let state = view.drawn();
            let row = state.file_metrics().row;
            (
                cursor as f32 * row - view.scroll_y(),
                row,
                f32::from(state.drawn.bounds.size.height),
            )
        }
    })
}

fn last_visible(cx: &mut TestAppContext, grid: bool) {
    let mut names: Vec<_> = (0..64).map(|i| format!("file-{i:02}.txt")).collect();
    let mut f = ready(cx, &names);
    if grid {
        set_grid(&mut f);
    }
    f.update(|picker, cx| picker.move_cursor(49, cx));
    let before = cursor_geometry(&mut f);
    assert_eq!(before.0 + before.1, before.2, "focus is on the bottom row");
    changed(&mut f);
    names.splice(0..0, ["added-00.txt".into(), "added-01.txt".into()]);
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-49.txt", 51);
    assert_eq!(filter_frame(&mut f).2, "file-49.txt");
    assert_eq!(cursor_geometry(&mut f), before, "focus is still visible");
}

#[gpui::test]
fn r5_last_visible_list(cx: &mut TestAppContext) {
    last_visible(cx, false);
}

#[gpui::test]
fn r5_last_visible_grid(cx: &mut TestAppContext) {
    last_visible(cx, true);
}

#[gpui::test]
fn r5_offscreen_cursor_stays_offscreen_but_visible_cursor_is_anchored(cx: &mut TestAppContext) {
    let mut names: Vec<_> = (0..64).map(|i| format!("file-{i:02}.txt")).collect();
    let mut f = ready(cx, &names);
    f.update(|picker, cx| picker.move_cursor(49, cx));
    set_scroll(&mut f, 100.);
    let before = cursor_geometry(&mut f);
    assert!(before.0 >= before.2);
    changed(&mut f);
    names.insert(0, "added-00.txt".into());
    snapshot(&mut f, &names, 2);
    located(&mut f, "file-49.txt", 50);
    assert_eq!(scroll(&mut f), 100.);
    let after = cursor_geometry(&mut f);
    assert!(after.0 >= after.2);

    // The same refresh with the focus in view must instead preserve its visible Y.
    f.update(|picker, cx| picker.move_cursor(50, cx));
    let before = cursor_geometry(&mut f);
    changed(&mut f);
    names.insert(0, "added-01.txt".into());
    snapshot(&mut f, &names, 3);
    located(&mut f, "file-49.txt", 51);
    assert_eq!(cursor_geometry(&mut f), before);
}
