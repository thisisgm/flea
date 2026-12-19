use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
};
use gpui::{point, px, Modifiers, TestAppContext};

fn reply(f: &mut Fixture, line: &str) {
    f.listing.say(Line::Reply(line.into()));
    f.cx.run_until_parked();
}

fn start(f: &mut Fixture) -> u64 {
    reply(f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    assert_eq!(f.read(|picker| picker.listing.state), "empty");
    start_query(f, "ctrl-f", "name")
}

fn start_query(f: &mut Fixture, key: &str, query: &str) -> u64 {
    let focus = f.read(|picker| picker.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.simulate_keystrokes(key);
    f.cx.run_until_parked();
    assert!(
        f.read(|picker| picker.search.owner.typing()),
        "{:?}",
        f.listing.sent()
    );
    f.cx.simulate_input(query);
    f.cx.run_until_parked();
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(&format!(r#""query":"{query}""#))));
    f.read(|picker| picker.search.owner.session.r#gen)
}

#[gpui::test]
fn enter_uses_the_result_base_only_after_its_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    f.cx.simulate_keystrokes("enter");
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"wrong.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":1}}"#
        ),
    );
    assert!(f.checks.sent().is_empty());
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"nested/name.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert!(f
        .checks
        .sent()
        .iter()
        .any(|line| line.contains("/d/nested/name.txt")));
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
}

#[gpui::test]
fn escape_rejects_late_results_and_reloads_the_folder(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    f.cx.simulate_keystrokes("escape");
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"old.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert!(!f.read(|picker| picker.search.owner.active()));
    assert!(f.read(|picker| picker.listing.names.is_empty()));
    let commands = f.listing.sent();
    assert!(commands
        .iter()
        .any(|line| line.contains(r#""c":"searchclose""#)));
    assert!(commands
        .last()
        .is_some_and(|line| line.contains(r#""c":"list""#)));
}

#[gpui::test]
fn save_filename_focus_routes_search_and_keeps_the_save_folder(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"original.txt"}"#,
        None,
    );
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    f.cx.run_until_parked();
    let field = f
        .read(|picker| picker.browse.filename.clone())
        .expect("save field");
    f.cx.update(|window, cx| {
        let focus = field.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.search.owner.typing()));
    f.cx.simulate_input("name");
    f.cx.simulate_keystrokes("enter");
    let generation = f.read(|picker| picker.search.owner.session.r#gen);
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"nested/name.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert_eq!(
        f.read(|picker| picker.listing.save_name.clone()),
        "name.txt"
    );
}

#[gpui::test]
fn contents_search_restores_grid_when_it_closes(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.set_view("grid", cx);
            window.focus(&picker.focus, cx);
        })
    });
    for key in ["shift-f", "ctrl-shift-f"] {
        f.cx.simulate_keystrokes(key);
        assert!(!f.read(|picker| picker.search.owner.active()));
    }
    f.cx.simulate_keystrokes("ctrl-g");
    f.cx.run_until_parked();
    f.update(|picker, cx| assert_eq!(picker.browse.listing.read(cx).view_mode(), "list"));
    assert!(!f.read(|picker| picker.toolbar_enabled(super::chrome_view::TOOLBAR_GRID)));
    f.cx.simulate_input("needle");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"searchcontents""#)));
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    f.update(|picker, cx| assert_eq!(picker.browse.listing.read(cx).view_mode(), "grid"));
}

fn land(f: &mut Fixture, generation: u64, stamp: usize, base: &str, rows: &[&str]) {
    let total = rows.len();
    let rows = rows.join(",");
    reply(
        f,
        &format!(
            r#"{{"t":"listed","n":{total},"path":"{base}","gen":{generation},"listing":{stamp}}}"#
        ),
    );
    reply(
        f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{rows}],"gen":{generation},"listing":{stamp}}}"#
        ),
    );
}

const FILE: &str =
    r#"{"n":"nested/name.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}"#;
const FILE_2: &str = r#"{"n":"name2.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}"#;
const FOLDER: &str = r#"{"n":"folder","d":true,"s":0,"m":0,"p":16877,"i":"folder"}"#;

#[gpui::test]
fn reentering_search_cancels_delayed_enter(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    f.cx.simulate_keystrokes("enter ctrl-f");
    assert!(f.read(|picker| picker.search.owner.typing()));
    land(&mut f, generation, 2, "/d", &[FILE]);
    assert!(f.checks.sent().is_empty());
    assert!(f.read(|picker| picker.search.enter_after.is_none()));
}

#[gpui::test]
fn enter_on_empty_settled_search_does_not_accept_a_watched_arrival(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    land(&mut f, generation, 2, "/d", &[]);
    reply(
        &mut f,
        &format!(
            r#"{{"t":"searched","n":0,"scanned":2,"ms":0,"cancelled":false,"gen":{generation},"walking":false}}"#
        ),
    );
    f.cx.simulate_keystrokes("enter");
    assert!(f.read(|picker| picker.search.enter_after.is_none()));
    land(&mut f, generation, 3, "/d", &[FILE]);
    assert!(f.checks.sent().is_empty());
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
fn empty_folder_search_and_superseded_open_result_disable_accept(cx: &mut TestAppContext) {
    let mut folder = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    let generation = start(&mut folder);
    land(&mut folder, generation, 2, "/d", &[]);
    assert!(!folder.read(|picker| picker.can_accept()));
    folder.update(|picker, cx| picker.accept(cx));
    assert!(folder.checks.sent().is_empty());

    let mut open = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut open);
    land(&mut open, generation, 2, "/d", &[FILE]);
    assert!(open.read(|picker| picker.can_accept()));
    open.cx.simulate_input("x");
    assert!(!open.read(|picker| picker.can_accept()));
    open.update(|picker, cx| picker.accept(cx));
    assert!(open.checks.sent().is_empty());
}

fn click_first_row(f: &mut Fixture) {
    let bounds = f.cx.debug_bounds("pk2-listing").unwrap();
    f.cx.simulate_click(bounds.origin + point(px(80.), px(15.5)), Modifiers::none());
    f.cx.run_until_parked();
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
