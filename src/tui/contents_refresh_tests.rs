use super::{
    action_key_tests::{drain, listing},
    contents_tests::{enter, land, metadata, receive, rows},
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

    let after = ["file1", "file2", "file3", "file4", "file5"];
    metadata(&mut m, &mut w, r#gen, 52, 0, &after);
    refreshing(&mut m, &mut w, r#gen, 52, after.len());
    rows(&mut m, &mut w, r#gen, 52, 0, &after);
    assert_eq!(m.filter, "file");
    answer(&mut m, &mut w, 52, "[0,1,2,3,4]");
    assert_eq!(m.current_path(), Some("/listing/file4".into()));
    assert_eq!(m.visible(), [2, 3, 4]);
    assert_eq!(m.selected, [0].into_iter().collect());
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
