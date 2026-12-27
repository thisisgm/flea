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
            r#"{{"t":"searchremap","gen":{gen},"from":51,"ok":true,"listing":52,"rows":[0],"cursor":3,"marks":[{{"row":0,"path":"file1","operable":true,"directory":false}}]}}"#
        ),
    );
    answer(&mut m, &mut w, 52, "[0,1,2,3,4]");
    assert!(window_requests(&mut w).is_empty());
    assert_eq!(m.current_path(), Some("/listing/file4".into()));
    assert_eq!(m.visible(), [2, 3, 4]);
    assert_eq!(m.selected, [0].into_iter().collect());
    assert_eq!(m.single_row().unwrap().1.name, "file1");
    assert!(m.selected_rows.is_empty(), "identity is available without row metadata");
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
fn tui_contents_refresh_restores_offscreen_marks_after_an_edit() {
    offscreen_marks(false);
}

#[test]
fn tui_contents_refresh_restores_offscreen_marks_after_renumbering() {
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
    remap_marks(&mut m, &mut w, r#gen, 52, &[(offset, "a")], None, true);
    assert!(super::contents::guarded(&m));
    remap_marks(&mut m, &mut w, r#gen, 52, &[(2 + offset, "c")], Some(last), false);

    let mut expected = Vec::new();
    if inserted {
        expected.push((last, 1));
        expected.push((4, 2));
    }
    assert_eq!(window_requests(&mut w), expected);

    if inserted {
        metadata(&mut m, &mut w, r#gen, 51, last, &["stale"]);
        rows(&mut m, &mut w, r#gen, 51, last, &["stale"]);
        assert!(super::contents::guarded(&m));
        metadata(&mut m, &mut w, r#gen, 52, last, &["f"]);
        rows(&mut m, &mut w, r#gen, 52, last, &["f"]);
        metadata(&mut m, &mut w, r#gen, 52, 4, &visible);
        rows(&mut m, &mut w, r#gen, 52, 4, &visible);
    }
    assert!(!super::contents::guarded(&m));
    assert!(m.selected_rows.is_empty());
    press(&mut m, &mut w, Key::character('v', ""));
    assert_eq!(m.selected, [offset, 2 + offset, last].into_iter().collect());
    wire::finish(w, reader);
}

fn remap_marks(
    m: &mut Model,
    w: &mut wire::Wire,
    r#gen: usize,
    listing: usize,
    marks: &[(usize, &str)],
    cursor: Option<usize>,
    more: bool,
) {
    let rows: Vec<_> = marks.iter().map(|&(index, _)| index).collect();
    let records = marks.iter().map(|(index, name)| format!(
        r#"{{"row":{index},"path":"{}","directory":false,"operable":true}}"#,
        crate::json::escape(name)
    )).collect::<Vec<_>>().join(",");
    let cursor = cursor.map_or("null".into(), |i| i.to_string());
    receive(m, w, &format!(
        r#"{{"t":"searchremap","gen":{gen},"from":51,"ok":true,"listing":{listing},"rows":{rows:?},"cursor":{cursor},"marks":[{records}],"more":{more}}}"#,
    ));
}

fn answer_filter(m: &mut Model, w: &mut wire::Wire, request: &crate::jsondoc::Json,
                 listing: usize, rows: &[usize]) {
    let id = count(request, "id");
    let query = text(request, "query");
    receive(m, w, &format!(
        r#"{{"t":"filtered","id":{id},"query":"{query}","listing":{listing},"rows":{rows:?}}}"#,
    ));
}

#[test]
fn tui_contents_refresh_scattered_marks_only_fetches_the_viewport() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    let names: Vec<_> = (0..4000)
        .map(|i| format!("f{i:05}{}.log", if i % 2 == 0 { 'x' } else { 'y' }))
        .collect();
    let first: Vec<_> = names[..6].iter().map(String::as_str).collect();
    let marks: Vec<_> = (0..names.len()).step_by(2).map(|i| (i, names[i].as_str())).collect();
    let indices: Vec<_> = marks.iter().map(|&(i, _)| i).collect();
    land(&mut m, &mut w, r#gen, 51, &first);
    m.total = names.len();
    m.resize_body(6);
    m.apply_filter("x".into(), &mut w).unwrap();
    let sent = drain(&mut w);
    answer_filter(&mut m, &mut w, sent.iter().find(|v| text(v, "c") == "filter").unwrap(), 51, &indices);
    press(&mut m, &mut w, Key::named("A", "ctrl"));
    assert_eq!(m.selected.len(), 2000);

    metadata(&mut m, &mut w, r#gen, 52, 0, &first[..3]);
    refreshing(&mut m, &mut w, r#gen, 52, names.len());
    rows(&mut m, &mut w, r#gen, 52, 0, &first[..3]);
    let sent = drain(&mut w);
    let remaps: Vec<_> = sent.iter().filter(|v| text(v, "c") == "searchremap").collect();
    assert_eq!(remaps.len(), 1);
    assert_eq!(remaps[0].get("rows").unwrap().as_array().unwrap().len(), 2000);
    let mut batches = marks.chunks(256).peekable();
    while let Some(batch) = batches.next() {
        let more = batches.peek().is_some();
        remap_marks(&mut m, &mut w, r#gen, 52, batch, (!more).then_some(0), more);
    }
    let mut followup = drain(&mut w);
    let request = followup.iter().find(|v| text(v, "c") == "filter").unwrap();
    answer_filter(&mut m, &mut w, request, 52, &indices);
    followup.extend(drain(&mut w));
    assert!(sent.len() + followup.len() <= 20, "{} refresh requests", sent.len() + followup.len());
    for window in followup.iter().filter(|v| text(v, "c") == "window") {
        assert_eq!(count(window, "count"), 1);
        assert!([0, 2, 4].contains(&count(window, "start")));
    }
    assert_eq!(m.selected.len(), 2000);
    press(&mut m, &mut w, Key::named("C", "ctrl"));
    let sent = drain(&mut w);
    let paths = sent.iter().find(|v| text(v, "c") == "paths").expect("copy reaches the backend");
    assert_eq!(count(paths, "listing"), 52);
    assert_eq!(paths.get("rows").unwrap().as_array().unwrap().len(), 2000);
    wire::finish(w, reader);
}

#[test]
fn tui_contents_refresh_keeps_offscreen_identity_when_the_filter_is_edited() {
    filter_changes_in_flight("keep");
}

#[test]
fn tui_contents_refresh_keeps_offscreen_identity_when_the_filter_is_cleared() {
    filter_changes_in_flight("");
}

fn filter_changes_in_flight(query: &str) {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    let before = ["keep-first", "drop-second", "keep-middle", "drop-last", "keep-cursor"];
    land(&mut m, &mut w, r#gen, 51, &before);
    m.resize_body(4);
    m.apply_filter("-".into(), &mut w).unwrap();
    let sent = drain(&mut w);
    answer_filter(&mut m, &mut w, sent.iter().find(|v| text(v, "c") == "filter").unwrap(), 51, &[0, 1, 2, 3, 4]);
    press(&mut m, &mut w, Key::character('v', ""));
    m.cursor = 4;
    m.window(&mut w).unwrap();
    drain(&mut w);

    metadata(&mut m, &mut w, r#gen, 52, 3, &before[3..]);
    refreshing(&mut m, &mut w, r#gen, 52, 5);
    rows(&mut m, &mut w, r#gen, 52, 3, &before[3..]);
    remap_marks(&mut m, &mut w, r#gen, 52, &[(0, "keep-first")], Some(4), false);
    let sent = drain(&mut w);
    let old = sent.iter().find(|v| text(v, "c") == "filter").unwrap();
    m.apply_filter(query.into(), &mut w).unwrap();
    answer_filter(&mut m, &mut w, old, 52, &[0, 1, 2, 3, 4]);
    if !query.is_empty() {
        let sent = drain(&mut w);
        let new = sent.iter().find(|v| text(v, "c") == "filter").unwrap();
        answer_filter(&mut m, &mut w, new, 52, &[0, 2, 4]);
    }
    assert!(!super::contents::guarded(&m));
    assert_eq!(m.single_row().unwrap().1.name, "keep-first");
    let fixture = crate::backend::testdir::TestDir::new("tui-filter-rename");
    let path = fixture.file("keep-first", "needle");
    m.path = fixture.path().to_owned();
    press(&mut m, &mut w, Key::named("F2", ""));
    assert_eq!(m.editor.as_ref().unwrap().path, path);
    wire::finish(w, reader);
}

#[test]
fn tui_contents_refresh_guards_marks_without_safe_current_identities() {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "default");
    let r#gen = enter(&mut m, &mut w, "needle");
    land(&mut m, &mut w, r#gen, 51, &["first", "unsafe", "unloaded", "visible"]);
    m.selected.extend([0, 1, 2]);
    m.cursor = 3;
    m.top = 3;
    m.resize_body(4);
    metadata(&mut m, &mut w, r#gen, 52, 3, &["visible"]);
    refreshing(&mut m, &mut w, r#gen, 52, 4);
    rows(&mut m, &mut w, r#gen, 52, 3, &["visible"]);
    remap_marks(&mut m, &mut w, r#gen, 51, &[(0, "first")], None, true);
    receive(&mut m, &mut w, &format!(
        r#"{{"t":"searchremap","gen":{gen},"from":51,"listing":52,"ok":true,"rows":[0,1,2],"cursor":3,"marks":[{{"row":1,"path":"unsafe","directory":false,"operable":false}},{{"row":2,"path":"../outside","directory":false,"operable":true}}]}}"#,
    ));
    for index in 0..3 {
        m.selected = [index].into_iter().collect();
        assert!(super::contents::guarded(&m), "mark {index}");
    }
    wire::finish(w, reader);
}

fn window_requests(wire: &mut wire::Wire) -> Vec<(usize, usize)> {
    drain(wire)
        .iter()
        .filter(|line| text(line, "c") == "window")
        .map(|line| (count(line, "start"), count(line, "count")))
        .collect()
}
