use super::{
    action_key_tests::{drain, listing},
    contents_tests::{enter, land, metadata, press, receive, rows},
    input::Key,
    model::Model,
    wire::{self, count, text},
};

fn refreshing(m: &mut Model, w: &mut wire::Wire, r#gen: usize, listing: usize, total: usize) {
    receive(
        m,
        w,
        &format!(
            r#"{{"t":"listed","path":"/listing","gen":{gen},"listing":{listing},"n":{total},"windowCount":2}}"#
        ),
    );
}

#[test]
fn tui_contents_refresh_keeps_marks_and_filtered_scroll_after_renumbering() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    let before = ["file0", "file1", "file2", "file3", "file4", "file5"];
    land(&mut m, &mut w, r#gen, 51, &before);
    m.resize_body(6);
    m.apply_filter("file".into(), &mut w).unwrap();
    let answer = |m: &mut Model, w: &mut wire::Wire, listing, indices| {
        let sent = drain(w);
        let request = sent
            .iter()
            .find(|line| text(line, "c") == "filter")
            .unwrap();
        let id = count(request, "id");
        receive(
            m,
            w,
            &format!(
                r#"{{"t":"filtered","id":{id},"listing":{listing},"query":"file","rows":{indices}}}"#
            ),
        );
    };
    answer(&mut m, &mut w, 51, "[0,1,2,3,4,5]");
    m.cursor = 4;
    m.selected.insert(1);
    m.remember_selection();
    m.window(&mut w).unwrap();
    assert_eq!(m.visible(), [2, 3, 4]);

    let after = ["file3", "file4", "file5"];
    metadata(&mut m, &mut w, r#gen, 52, 2, &after);
    refreshing(&mut m, &mut w, r#gen, 52, 5);
    rows(&mut m, &mut w, r#gen, 52, 2, &after);
    assert_eq!(m.filter, "file");
    drain(&mut w);
    receive(
        &mut m,
        &mut w,
        &format!(
            r#"{{"t":"searchremap","gen":{gen},"from":51,"ok":true,"listing":52,"rows":[0],"cursor":3}}"#
        ),
    );
    answer(&mut m, &mut w, 52, "[0,1,2,3,4]");
    assert_eq!(window_requests(&mut w), [(0, 1), (2, 3)]);
    metadata(&mut m, &mut w, r#gen, 52, 0, &["file1"]);
    rows(&mut m, &mut w, r#gen, 52, 0, &["file1"]);
    metadata(&mut m, &mut w, r#gen, 52, 2, &after);
    rows(&mut m, &mut w, r#gen, 52, 2, &after);
    assert_eq!(m.current_path(), Some("/listing/file4".into()));
    assert_eq!(m.visible(), [2, 3, 4]);
    assert_eq!(m.selected, [0].into_iter().collect());
    assert_eq!(m.selected_rows.get(&0).unwrap().name, "file1");
    assert!(!super::contents::guarded(&m));
    wire::finish(w, reader);
}

#[test]
fn tui_contents_refresh_remaps_the_cursor_outside_the_returned_window() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    land(
        &mut m,
        &mut w,
        r#gen,
        51,
        &["file0", "file1", "file2", "file3", "file4"],
    );
    m.resize_body(4);
    m.cursor = 4;
    m.top = 3;
    m.rows.remove(&0);
    m.selected.insert(0);

    metadata(&mut m, &mut w, r#gen, 52, 3, &["other3", "other4"]);
    refreshing(&mut m, &mut w, r#gen, 52, 6);
    rows(&mut m, &mut w, r#gen, 52, 3, &["other3", "other4"]);
    let sent = drain(&mut w);
    let remap = sent
        .iter()
        .find(|line| text(line, "c") == "searchremap")
        .unwrap();
    assert!(super::contents::guarded(&m));
    assert_eq!(count(remap, "from"), 51);
    receive(
        &mut m,
        &mut w,
        &format!(
            r#"{{"t":"searchremap","gen":{gen},"from":51,"ok":true,"listing":52,"rows":[1],"cursor":5}}"#
        ),
    );
    assert_eq!(m.selected, [1].into_iter().collect());
    assert_eq!((m.cursor, m.top), (5, 3));
    metadata(&mut m, &mut w, r#gen, 52, 5, &["file4"]);
    rows(&mut m, &mut w, r#gen, 52, 5, &["file4"]);
    metadata(&mut m, &mut w, r#gen, 52, 3, &["other3", "other4"]);
    rows(&mut m, &mut w, r#gen, 52, 3, &["other3", "other4"]);
    assert_eq!(m.current_path(), Some("/listing/file4".into()));
    assert_eq!((m.cursor, m.top), (5, 3));

    metadata(&mut m, &mut w, r#gen, 53, 0, &["only"]);
    refreshing(&mut m, &mut w, r#gen, 53, 1);
    rows(&mut m, &mut w, r#gen, 53, 0, &["only"]);
    let sent = drain(&mut w);
    let remap = sent
        .iter()
        .find(|line| text(line, "c") == "searchremap")
        .unwrap();
    assert_eq!(count(remap, "from"), 52);
    receive(
        &mut m,
        &mut w,
        &format!(
            r#"{{"t":"searchremap","gen":{gen},"from":52,"ok":true,"listing":53,"rows":[],"cursor":null}}"#
        ),
    );
    assert_eq!((m.cursor, m.top), (0, 0));
    assert_eq!(m.current_path(), Some("/listing/only".into()));
    wire::finish(w, reader);
}

#[test]
fn tui_contents_refresh_fetches_offscreen_marks_after_an_edit() {
    offscreen_marks(false);
}

#[test]
fn tui_contents_refresh_fetches_offscreen_marks_after_renumbering() {
    offscreen_marks(true);
}

fn offscreen_marks(inserted: bool) {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    land(&mut m, &mut w, r#gen, 51, &["a", "b", "c", "d", "e", "f"]);
    m.resize_body(4);
    press(&mut m, &mut w, Key::character('v', ""));
    m.cursor = 2;
    press(&mut m, &mut w, Key::character('v', ""));
    m.cursor = 5;
    m.top = 4;
    let offset = usize::from(inserted);
    let last = 5 + offset;

    let visible = if inserted { ["d", "e"] } else { ["e", "f"] };
    metadata(&mut m, &mut w, r#gen, 52, 4, &visible);
    refreshing(&mut m, &mut w, r#gen, 52, last + 1);
    rows(&mut m, &mut w, r#gen, 52, 4, &visible);
    drain(&mut w);
    receive(
        &mut m,
        &mut w,
        &format!(
            r#"{{"t":"searchremap","gen":{gen},"from":51,"ok":true,"listing":52,"rows":[{offset},{}],"cursor":{last}}}"#,
            2 + offset
        ),
    );

    let mut expected = vec![(offset, 1), (2 + offset, 1)];
    if inserted {
        expected.push((last, 1));
    }
    expected.push((4, 2));
    assert_eq!(window_requests(&mut w), expected);
    metadata(&mut m, &mut w, r#gen, 51, offset, &["stale"]);
    rows(&mut m, &mut w, r#gen, 51, offset, &["stale"]);
    assert!(super::contents::guarded(&m));

    for (index, name) in [(offset, "a"), (2 + offset, "c"), (last, "f")] {
        metadata(&mut m, &mut w, r#gen, 52, index, &[name]);
        rows(&mut m, &mut w, r#gen, 52, index, &[name]);
    }
    metadata(&mut m, &mut w, r#gen, 52, 4, &visible);
    rows(&mut m, &mut w, r#gen, 52, 4, &visible);
    assert!(!super::contents::guarded(&m));
    assert_eq!(m.selected_rows.get(&offset).unwrap().name, "a");
    assert_eq!(m.selected_rows.get(&(2 + offset)).unwrap().name, "c");
    press(&mut m, &mut w, Key::character('v', ""));
    assert_eq!(m.selected, [offset, 2 + offset, last].into_iter().collect());
    wire::finish(w, reader);
}

fn window_requests(wire: &mut wire::Wire) -> Vec<(usize, usize)> {
    drain(wire)
        .iter()
        .filter(|line| text(line, "c") == "window")
        .map(|line| (count(line, "start"), count(line, "count")))
        .collect()
}
