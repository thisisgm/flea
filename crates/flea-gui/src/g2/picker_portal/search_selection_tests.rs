use super::*;

#[gpui::test]
fn picker_search_field_stays_inset_from_header_results_and_frame(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FILE]);

    let assert_inset = |f: &mut Fixture| {
        let field = f.cx.debug_bounds("picker-search-strip").unwrap();
        let header = f.cx.debug_bounds("pk2-header").unwrap();
        let results = f.cx.debug_bounds("pk2-listing").unwrap();
        assert!(field.left() - results.left() >= px(4.));
        assert!(results.right() - field.right() >= px(4.));
        assert!(field.top() - header.bottom() >= px(4.));
        assert!(results.top() - field.bottom() >= px(4.));
    };
    assert_inset(&mut f);
    click_first_row(&mut f);
    f.cx.simulate_keystrokes("space");
    f.cx.run_until_parked();
    assert_inset(&mut f);
}

#[gpui::test]
fn clicking_a_search_row_commits_the_line_for_mark_and_reveal(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FILE]);
    click_first_row(&mut f);
    assert!(!f.read(|picker| picker.search.owner.typing()));
    f.cx.simulate_keystrokes("space");
    assert!(f
        .checks
        .sent()
        .iter()
        .any(|line| line.contains("/d/nested/name.txt")));
    f.cx.simulate_keystrokes("o");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"list""#) && line.contains(r#""path":"/d/nested""#)));
}

#[gpui::test]
fn range_and_select_all_cannot_resolve_a_superseded_search(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FILE, FILE_2]);
    f.cx.simulate_input("x");
    f.cx.simulate_keystrokes("shift-down enter ctrl-a");
    assert!(!f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"paths""#)));
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn select_all_uses_only_operable_contents_rows(cx: &mut TestAppContext) {
    use flea::ui_logic_file_search::{ContentsMatch, ContentsMatches};

    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    let generation = start_query(&mut f, "ctrl-g", "name");
    let batch = ContentsMatches {
        r#gen: generation,
        listing: 2,
        start: 0,
        matches: [b"nested/name.txt".as_slice(), b"name2.txt"]
            .into_iter()
            .enumerate()
            .map(|(row, bytes)| ContentsMatch {
                row,
                path: String::from_utf8_lossy(bytes).into_owned(),
                path_bytes: bytes.to_vec(),
                line_no: 1,
                line: "name".into(),
                operable: row == 0,
            })
            .collect(),
    };
    reply(&mut f, &batch.line());
    land(&mut f, generation, 2, "/d", &[FILE, FILE_2]);
    click_first_row(&mut f);
    f.cx.simulate_keystrokes("ctrl-a");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"paths","rows":[0],"listing":2}"#));
}

#[gpui::test]
fn superseded_search_discards_the_previous_paths_answer(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[FILE, FILE_2]);
    click_first_row(&mut f);
    f.cx.simulate_keystrokes("ctrl-a");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line == r#"{"c":"paths","rows":[0,1],"listing":2}"#));
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.simulate_input("x");
    reply(
        &mut f,
        r#"{"t":"paths","paths":["/d/nested/name.txt","/d/name2.txt"]}"#,
    );
    assert!(f.checks.sent().is_empty());
}

pub(super) fn contents_window(f: &mut Fixture, generation: u64, start: usize, end: usize) {
    use flea::ui_logic_file_search::{ContentsMatch, ContentsMatches};
    let matches: Vec<_> = (start..end)
        .map(|row| {
            let path = format!("name{row}.txt");
            ContentsMatch {
                row,
                path_bytes: path.as_bytes().to_vec(),
                path,
                line_no: 1,
                line: "name".into(),
                operable: row != 1,
            }
        })
        .collect();
    let rows = matches
        .iter()
        .map(|hit| {
            format!(
                r#"{{"n":"{}","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}"#,
                hit.path
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let batch = ContentsMatches {
        r#gen: generation,
        listing: 2,
        start,
        matches,
    };
    reply(f, &batch.window_line(start));
    window(f, 2, start, &rows, Some(generation));
}

pub(super) fn last_paths(f: &Fixture) -> Vec<usize> {
    let line = f
        .listing
        .sent()
        .into_iter()
        .rev()
        .find(|line| flea::json::field_str(line, "c").as_deref() == Some("paths"))
        .expect("a paths request");
    let doc = flea::jsondoc::parse(&line).unwrap();
    assert_eq!(flea::json::field_usize(&line, "listing"), Some(2));
    doc.get("rows")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|row| match row {
            flea::jsondoc::Json::Num(value) => value.parse().unwrap(),
            _ => panic!("row index"),
        })
        .collect()
}

pub(super) fn settle_selection(f: &mut Fixture) {
    reply(f, r#"{"t":"paths","paths":["/d/name0.txt"]}"#);
    let last = f.checks.sent().last().cloned().unwrap();
    let id = flea::json::field_usize(&last, "id").unwrap();
    f.checks.say(Line::Reply(format!(
        r#"{{"t":"picker","id":{id},"op":"select","ok":true,"marks":[]}}"#
    )));
    f.cx.run_until_parked();
}

#[gpui::test]
fn recent_folder_result_enables_choose_with_pointer_and_keyboard(cx: &mut TestAppContext) {
    for pointer in [true, false] {
        let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
        f.update(|picker, cx| picker.open_folder("flea:recent", cx));
        reply(
            &mut f,
            r#"{"t":"listed","n":0,"path":"/","listing":1,"pickerGen":2}"#,
        );
        reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
        assert_eq!(
            f.read(|picker| picker.listing.location.clone()),
            "flea:recent"
        );
        let generation = start_query(&mut f, "ctrl-f", "folder");
        land(&mut f, generation, 2, "/home/test", &[FOLDER]);
        assert!(f.read(|picker| picker.can_accept()));
        let focus = f.update(|picker, cx| {
            let answer = picker.chrome.answer.clone();
            assert!(picker.focus_stops(cx).contains(&answer));
            answer
        });
        if pointer {
            let button = f.cx.debug_bounds("picker-answer").unwrap();
            f.cx.simulate_click(button.center(), Modifiers::none());
        } else {
            // Clicking the result commits the query before moving focus to Choose.
            click_first_row(&mut f);
            f.cx.update(|window, cx| window.focus(&focus, cx));
            f.cx.simulate_keystrokes("enter");
        }
        assert!(f
            .checks
            .sent()
            .iter()
            .any(|line| line.contains("/home/test/folder")));
    }
}

#[gpui::test]
fn contents_selection_spans_three_windows_with_bounded_metadata(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    let generation = start_query(&mut f, "ctrl-g", "name");
    let page = 90;
    let total = 250;
    listed(&mut f, generation, total);
    contents_window(&mut f, generation, 0, page);
    click_first_row(&mut f);
    let valid: Vec<_> = (0..total).filter(|&row| row != 1).collect();
    f.cx.simulate_keystrokes("ctrl-a");
    assert_eq!(last_paths(&f), valid);
    settle_selection(&mut f);

    contents_window(&mut f, generation, page, 2 * page);
    f.cx.simulate_keystrokes("ctrl-a");
    assert_eq!(last_paths(&f), valid);
    settle_selection(&mut f);

    f.update(|picker, cx| picker.move_cursor(2 * page - 2, cx));
    let sent = f.listing.sent().len();
    f.cx.simulate_keystrokes("shift-down shift-down");
    assert_eq!(f.read(|picker| picker.listing.cursor), 2 * page);
    assert!(f.listing.sent()[sent..]
        .iter()
        .any(|line| line.contains(r#""c":"window""#)));
    assert_eq!(last_paths(&f), [178, 179]);
    settle_selection(&mut f);
    assert_eq!(last_paths(&f), [178, 179, 180]);
    settle_selection(&mut f);

    contents_window(&mut f, generation, 2 * page, total);
    assert!(f.read(|picker| picker.search.owner.matches.line(2, 1).is_none()));
    f.cx.simulate_keystrokes("ctrl-a");
    // The full snapshot filters the now-uncached nonoperable row on the backend.
    assert_eq!(last_paths(&f), (0..total).collect::<Vec<_>>());
}
