//! Grid picture reuse and request policy across relists.
use super::*;

#[gpui::test]
fn a_relist_of_the_same_folder_carries_each_picture_by_its_source_facts(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx, "{}");
    first_settle(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(1, PICTURE));
    deliver(cx, handle, &thumbed(5, PICTURE));
    cx.run_until_parked();
    step(cx, handle);
    handle
        .update(cx, |shell, _, _| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            let mut rows = pane.held.rows.clone();
            rows.swap(1, 2);
            rows[5].size += 1;
            pane.held = Rc::new(Held {
                rows,
                listing: pane.held.listing + 1,
                ..*pane.held
            });
        })
        .unwrap();
    step(cx, handle);
    assert_eq!(
        read(cx, handle, |shell| drawn(shell, 2).1),
        Some((128, 6)),
        "photo.png moved to row 2 with its picture"
    );
    assert_eq!(read(cx, handle, |shell| drawn(shell, 1).1), None);
    assert_eq!(
        read(cx, handle, |shell| drawn(shell, 5).1),
        None,
        "a changed file is not carried"
    );
}

#[gpui::test]
fn an_unknown_class_is_asked_once_at_the_settle_and_a_network_folder_asks_the_cache_only(
    cx: &mut TestAppContext,
) {
    let (handle, mut lines) = open(cx, "{}");
    step(cx, handle);
    drained(&mut lines);
    settle(cx, handle, 70);
    let asked = drained(&mut lines);
    assert_eq!(asked.len(), 2);
    assert!(asked[0].ends_with(r#"],"cacheOnly":true}"#));
    assert_eq!(asked[1], FSINFO);
    settle(cx, handle, 240);
    assert!(
        drained(&mut lines).is_empty(),
        "the class is asked once per listing"
    );
    deliver(
        cx,
        handle,
        r#"{"t":"fsinfo","path":"/files","class":"network"}"#,
    );
    step(cx, handle);
    settle(cx, handle, 70);
    assert!(
        drained(&mut lines).is_empty(),
        "the cache lookup is already outstanding"
    );
}

#[gpui::test]
fn thumbnails_off_ask_nothing_and_images_ask_pictures_only(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx, r#"{"preview":{"thumbnails":"off"}}"#);
    let asked = first_settle(cx, handle, &mut lines);
    assert!(
        asked.iter().all(|line| !line.contains("thumb")),
        "{asked:?}"
    );
    let (handle, mut lines) = open(cx, r#"{"preview":{"thumbnails":"images"}}"#);
    let asked = first_settle(cx, handle, &mut lines);
    assert!(
        asked.contains(&r#"{"c":"thumb","rows":[1],"cacheOnly":false}"#.to_owned()),
        "{asked:?}"
    );
}

fn visit(cx: &mut TestAppContext, handle: WindowHandle<Shell>, path: &str, rows: Vec<RowFacts>) {
    handle
        .update(cx, |shell, _, _| {
            let host = shell.panes[0].as_mut().unwrap();
            host.path = path.into();
            host.pane.held = Rc::new(Held {
                rows,
                listing: host.pane.held.listing + 1,
                ..*host.pane.held
            });
        })
        .unwrap();
}

#[gpui::test]
fn back_draws_the_left_folders_pictures_in_its_first_frame(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx, "{}");
    first_settle(cx, handle, &mut lines);
    deliver(cx, handle, &thumbed(1, PICTURE));
    deliver(cx, handle, &thumbed(5, PICTURE));
    cx.run_until_parked();
    step(cx, handle);
    let home = read(cx, handle, |shell| {
        shell.panes[0].as_ref().unwrap().pane.held.rows.clone()
    });
    let mut other = home.clone();
    for row in &mut other {
        row.name = format!("other-{}", row.name);
    }
    visit(cx, handle, "/files/other", other.clone());
    step(cx, handle);
    assert_eq!(read(cx, handle, |shell| drawn(shell, 1).1), None);

    let mut changed = home.clone();
    changed[5].mtime += 1;
    visit(cx, handle, "/files", changed);
    // One frame, with no settle, backend answer or decode after it.
    handle
        .update(cx, |shell, window, cx| shell.sync_grid_pictures(window, cx))
        .unwrap();
    frame(cx, handle);
    assert_eq!(
        read(cx, handle, |shell| drawn(shell, 1).1),
        Some((128, 6)),
        "photo.png is back with its picture in frame one"
    );
    assert_eq!(
        read(cx, handle, |shell| drawn(shell, 5).1),
        None,
        "clip.mp4 changed while it was away"
    );
}
