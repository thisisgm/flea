use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
};
use gpui::{point, px, Modifiers, TestAppContext};

fn reply(f: &mut Fixture, line: &str) {
    f.listing.say(Line::Reply(line.into()));
    f.cx.run_until_parked();
}

#[path = "search_accept_tests.rs"]
mod accept;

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

#[path = "search_selection_tests.rs"]
mod selection;

#[path = "search_keyboard_tests.rs"]
mod keyboard;

#[path = "paste_search_tests.rs"]
mod paste;

#[gpui::test]
fn recent_search_backspace_keeps_home_for_open_and_choose(cx: &mut TestAppContext) {
    const NOTES: &str = r#"{"n":"notes.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}"#;
    for (request, row, path) in [
        (r#"{"folder":"/d"}"#, NOTES, "/home/test/notes.txt"),
        (
            r#"{"folder":"/d","directory":true}"#,
            FOLDER,
            "/home/test/folder",
        ),
    ] {
        let mut f = fixture(cx, request, None);
        f.update(|picker, cx| picker.open_folder("flea:recent", cx));
        reply(
            &mut f,
            r#"{"t":"listed","n":0,"path":"/","listing":1,"pickerGen":2}"#,
        );
        reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
        let typed = start_query(&mut f, "ctrl-f", "a");
        f.cx.simulate_keystrokes("backspace");
        let generation = f.read(|picker| {
            assert_eq!(picker.listing.location, "flea:recent");
            assert!(picker.search.owner.session.query.is_empty());
            picker.search.owner.session.r#gen
        });
        assert!(generation > typed);
        land(&mut f, generation, 2, "/home/test", &[row]);
        assert!(f.read(|picker| picker.can_accept()));
        let button = f.cx.debug_bounds("picker-answer").unwrap();
        f.cx.simulate_click(button.center(), Modifiers::none());
        assert!(f.checks.sent().iter().any(|line| line.contains(path)));
    }
}

fn listed(f: &mut Fixture, generation: u64, total: usize) {
    reply(
        f,
        &format!(r#"{{"t":"listed","n":{total},"path":"/d","gen":{generation},"listing":2}}"#),
    );
}

fn window(f: &mut Fixture, stamp: usize, start: usize, rows: &str, generation: Option<u64>) {
    let query = generation.map_or_else(String::new, |generation| format!(r#","gen":{generation}"#));
    reply(
        f,
        &format!(r#"{{"t":"rows","start":{start},"rows":[{rows}],"listing":{stamp}{query}}}"#),
    );
}

#[gpui::test]
fn settled_enter_with_cursor_off_window_ignores_a_watched_refresh(cx: &mut TestAppContext) {
    off_window_enter(cx, false);
}

#[gpui::test]
fn walking_enter_with_cursor_off_window_ignores_a_partial_refresh(cx: &mut TestAppContext) {
    off_window_enter(cx, true);
}

fn off_window_enter(cx: &mut TestAppContext, walking: bool) {
    let mut f = fixture(cx, r#"{"folder":"/d","multiple":true}"#, None);
    let generation = start(&mut f);
    let total = 250;
    listed(&mut f, generation, total);
    window(&mut f, 2, 0, FILE, Some(generation));
    reply(
        &mut f,
        &format!(
            r#"{{"t":"searched","n":{total},"scanned":{total},"ms":0,"gen":{generation},"walking":{walking}}}"#
        ),
    );
    click_first_row(&mut f);
    assert!(!f.read(|picker| picker.search.owner.typing()));
    assert!(
        f.read(|picker| picker.search.owner.session.running == walking
            && picker.search.owner.session.answered == generation)
    );
    let sent = f.listing.sent().len();
    super::pointer_tests::notch(&mut f, -250., false);
    let (start, count) = f.listing.sent()[sent..]
        .iter()
        .find_map(|line| {
            (flea::json::field_str(line, "c").as_deref() == Some("window")).then(|| {
                (
                    flea::json::field_usize(line, "start").unwrap(),
                    flea::json::field_usize(line, "count").unwrap(),
                )
            })
        })
        .expect("wheel requested another window");
    assert!(start > 0);
    let rows = vec![FILE_2; count.min(total - start)].join(",");
    window(&mut f, 2, start, &rows, None);
    f.update(|picker, cx| {
        assert_eq!(picker.listing.cursor, 0);
        assert!(picker
            .browse
            .listing
            .read(cx)
            .listing()
            .held()
            .row(0)
            .is_none());
    });
    f.cx.simulate_keystrokes("enter");
    assert!(f.read(|picker| picker.search.enter_after.is_none() && picker.search.enter_window.is_none()));
    land(&mut f, generation, 3, "/d", &[FILE_2]);
    assert!(f.read(|picker| picker.search.enter_after.is_none()));
    assert!(f.checks.sent().is_empty());
}

#[gpui::test]
fn enter_waits_for_the_exact_cursor_window(cx: &mut TestAppContext) {
    for replace in [false, true] {
        let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
        let generation = start(&mut f);
        listed(&mut f, generation, 250);
        window(&mut f, 2, 0, FILE, Some(generation));
        click_first_row(&mut f);
        let sent = f.listing.sent().len();
        f.update(|picker, cx| picker.move_cursor(100, cx));
        assert!(f.listing.sent()[sent..]
            .iter()
            .any(|line| line.contains(r#""c":"window""#)));
        f.cx.simulate_keystrokes("enter");
        assert_eq!(f.read(|picker| picker.search.enter_window), Some((2, 100)));
        assert!(f.read(|picker| picker.search.enter_after.is_none()));
        assert!(f.checks.sent().is_empty());

        if replace {
            land(&mut f, generation, 3, "/d", &[FILE]);
        }
        window(&mut f, 2, 100, FILE_2, None);
        assert!(f.read(|picker| picker.search.enter_window.is_none()));
        if replace {
            assert!(f.checks.sent().is_empty());
        } else {
            let checks = f.checks.sent();
            assert_eq!(checks.len(), 1);
            assert!(checks[0].contains("/d/name2.txt"));
        }
    }
}
