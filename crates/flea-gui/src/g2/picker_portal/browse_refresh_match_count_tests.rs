use super::*;

fn send_matches(f: &mut Fixture, names: &[String], rows: &[usize], stamp: usize, close: bool) {
    if close {
        let id = asked_filter(f);
        filter(
            f,
            &format!(
                r#"{{"t":"filtered","id":{id},"query":"ntoes","n":{},"rows":[],"close":{rows:?},"listing":{stamp}}}"#,
                names.len()
            ),
        );
    } else {
        filter_rows(f, "z-", names.len(), rows, stamp);
    }
}

fn deleted_match(cx: &mut TestAppContext, gone: usize, watch_first: bool, close: bool) {
    let mut names: Vec<_> = (0..41).map(|i| format!("a-{i:02}.txt")).collect();
    let (prefix, query) = if close {
        ("notes", "ntoes")
    } else {
        ("z", "z-")
    };
    names.extend((41..44).map(|i| format!("{prefix}-{i}.txt")));
    let mut f = partial_query(cx, &names, query);
    if gone != 41 {
        f.update(|picker, cx| picker.move_cursor(gone, cx));
    }
    send_matches(&mut f, &names, &[41, 42, 43], 1, close);
    assert_eq!(f.read(|picker| picker.listing.cursor), gone);
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));
    if watch_first {
        changed(&mut f);
    }
    keys(&mut f, "enter");
    if !watch_first {
        assert_eq!(f.read(|picker| picker.find.enter_window), Some((1, gone)));
        changed(&mut f);
    }

    names.remove(gone);
    listed_prefix(&mut f, &names, 2);
    if !f.read(|picker| picker.browse.route.leaf.is_empty()) {
        locate_requested_row(&mut f, &names);
    }
    send_matches(&mut f, &names, &[41, 42], 2, close);
    if f.read(|picker| picker.listing.state) == "loading" {
        reply_rows(&mut f, 0, &names, 2);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), gone.min(42));
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());

    keys(&mut f, "enter");
    answer_for(&f, &format!("{prefix}-42.txt"));
}

#[gpui::test]
fn r11_return_before_watch_drops_deleted_first_match(cx: &mut TestAppContext) {
    deleted_match(cx, 41, false, false);
}

#[gpui::test]
fn r11_watch_before_return_drops_deleted_last_match(cx: &mut TestAppContext) {
    deleted_match(cx, 43, true, false);
}

#[gpui::test]
fn r11_return_before_watch_drops_deleted_last_match(cx: &mut TestAppContext) {
    deleted_match(cx, 43, false, false);
}

#[gpui::test]
fn r11_return_before_watch_drops_deleted_close_match(cx: &mut TestAppContext) {
    deleted_match(cx, 41, false, true);
}

#[gpui::test]
fn r11_return_after_move_drops_added_exact_match(cx: &mut TestAppContext) {
    let mut names: Vec<_> = (0..41).map(|i| format!("a-{i:02}.txt")).collect();
    names.extend((41..44).map(|i| format!("z-{i}.txt")));
    let mut f = partial_query(cx, &names, "z-");
    filter_rows(&mut f, "z-", names.len(), &[41, 42, 43], 1);
    f.update(|picker, cx| {
        picker.find_update(
            |owner, pane| {
                owner.commit(pane);
                None
            },
            cx,
        )
    });
    changed(&mut f);
    keys(&mut f, "down enter");
    assert_eq!(f.read(|picker| picker.listing.cursor), 42);
    assert!(f.read(|picker| picker.listing.cursor_file.is_none()));

    names.insert(42, "z-41b.txt".into());
    listed_prefix(&mut f, &names, 2);
    filter_rows(&mut f, "z-", names.len(), &[41, 42, 43, 44], 2);
    if f.read(|picker| picker.listing.state) == "loading" {
        reply_rows(&mut f, 0, &names, 2);
    }
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(f.read(|picker| picker.listing.cursor), 42);
    assert!(f.checks.sent().is_empty(), "{:?}", f.checks.sent());
    keys(&mut f, "enter");
    answer_for(&f, "z-41b.txt");
}
