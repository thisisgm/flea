//! Picker keyboard actions through the rendered window and portal request wires.
use super::{
    ey313_tests::draw,
    process::Line,
    side_button_tests::{echo, failed, landed},
    tests::fixture::{fixture, Fixture},
};
use gpui::{KeyDownEvent, Keystroke, Modifiers, TestAppContext};

fn list_rows(f: &mut Fixture, rows: &str, count: usize) {
    f.cx.run_until_parked();
    let tag = echo(f, "/d");
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"listed","n":{count},"v":1,"w":true,"path":"/d"{tag}}}"#
    )));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"rows":[{rows}],"listing":1{tag}}}"#
    )));
    f.cx.run_until_parked();
    draw(f);
}

fn focus_listing(f: &mut Fixture) {
    let focus = f.read(|p| p.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
}

const FILE: &str = r#"{"n":"notes.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}"#;
const FOLDER: &str = r#"{"n":"sub","d":true,"s":0,"m":0,"p":16877,"i":"folder"}"#;
const LINK: &str = r#"{"n":"link","d":false,"s":0,"m":0,"p":41471,"i":"folder"}"#;

#[gpui::test]
fn list_browse_in_opens_folder_links_and_history_forward_survives_refusal(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    list_rows(&mut f, &format!("{FILE},{LINK}"), 2);
    focus_listing(&mut f);
    f.cx.simulate_keystrokes("right");
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d");
    assert!(f.checks.sent().is_empty());
    f.cx.simulate_keystrokes("down l");
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d/link");
    landed(&mut f, "/d/link");
    f.cx.simulate_keystrokes("shift-h->H");
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d");
    landed(&mut f, "/d");
    f.cx.simulate_keystrokes("shift-l->L");
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d/link");
    failed(&mut f, "/d/link");
    assert_eq!(f.read(|p| p.chrome.ahead.clone()), ["/d/link"]);
    f.cx.simulate_keystrokes("shift-l->L");
    landed(&mut f, "/d/link");
    assert_eq!(f.read(|p| p.chrome.history.clone()), ["/d"]);
    assert!(f.read(|p| p.chrome.ahead.is_empty()));
}

#[gpui::test]
fn ctrl_enter_uses_the_current_folder_from_rail_or_cancel_even_when_empty(cx: &mut TestAppContext) {
    for (rail, rows, count) in [(true, LINK, 1), (false, "", 0)] {
        let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
        list_rows(&mut f, rows, count);
        let focus = f.read(|p| {
            if rail {
                p.rail.focus.clone()
            } else {
                p.chrome.cancel.clone()
            }
        });
        f.cx.update(|window, cx| window.focus(&focus, cx));
        f.cx.simulate_keystrokes("ctrl-enter");
        assert_eq!(
            f.checks.sent(),
            [r#"{"op":"mark","path":"/d","directory":true,"multiple":false,"c":"picker","id":1}"#]
        );
    }
}

#[gpui::test]
fn filter_confirmation_waits_for_current_answer_and_shift_enter_picks_the_link(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    list_rows(&mut f, &format!("{FILE},{LINK}"), 2);
    focus_listing(&mut f);
    f.cx.simulate_keystrokes("shift-enter");
    assert!(f.checks.sent().is_empty());
    f.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            key: "/".into(),
            key_char: Some("/".into()),
            ..Default::default()
        },
        is_held: false,
        prefer_character_input: false,
    });
    draw(&mut f);
    assert!(f.read(|p| p.find.owner.typing()));
    f.cx.simulate_input("li");
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("ctrl-enter shift-enter");
    assert!(f.checks.sent().is_empty());
    let id = f.read(|p| p.find.owner.asked().expect("filter request").id);
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"filtered","id":{id},"query":"li","n":2,"rows":[1],"ms":0.01,"listing":1}}"#
    )));
    f.cx.run_until_parked();
    f.cx.simulate_keystrokes("shift-enter");
    assert_eq!(
        f.checks.sent(),
        [r#"{"op":"select","paths":["/d/link"],"directory":true,"c":"picker","id":1}"#]
    );
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d");
}

#[gpui::test]
fn save_name_hands_off_to_rows_and_rename_reselects_the_stem(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","name":"draft.txt","folder":"/d"}"#,
        None,
    );
    list_rows(&mut f, &format!("{FILE},{LINK}"), 2);
    let field = f.read(|p| p.browse.filename.clone().expect("filename field"));
    let check_stem = |f: &mut Fixture| {
        f.cx.update(|window, cx| {
            assert!(field.read(cx).focus.is_focused(window));
            assert_eq!(field.read(cx).entry.selected, 0..5);
        });
    };
    check_stem(&mut f);
    f.cx.simulate_keystrokes("down");
    assert_eq!(f.read(|p| p.listing.cursor), 1);
    f.cx.simulate_keystrokes("r");
    check_stem(&mut f);
    f.cx.simulate_keystrokes("up f2");
    assert_eq!(f.read(|p| p.listing.cursor), 0);
    check_stem(&mut f);

    f.cx.simulate_event(KeyDownEvent {
        keystroke: Keystroke {
            key: "~".into(),
            key_char: Some("~".into()),
            modifiers: Modifiers::shift(),
            ..Default::default()
        },
        is_held: false,
        prefer_character_input: false,
    });
    assert_eq!(f.read(|p| p.listing.location.clone()), "/d");
    f.cx.simulate_input("~");
    assert_eq!(
        f.cx.update(|_, cx| field.read(cx).text().to_owned()),
        "~.txt"
    );
    f.cx.simulate_keystrokes("down alt-home");
    assert_eq!(f.read(|p| p.listing.location.clone()), "/home/test");
}

#[gpui::test]
fn ctrl_enter_in_save_requests_review_and_the_focused_replace_button_can_submit(
    cx: &mut TestAppContext,
) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","name":"notes.txt","folder":"/d"}"#,
        None,
    );
    list_rows(&mut f, FILE, 1);
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"save","ok":true,"review":1,"path":"/d/notes.txt","collision":true}"#
            .into(),
    ));
    f.settle(|f| f.read(|p| p.accept_state().save_ready()));
    f.cx.simulate_keystrokes("ctrl-enter");
    assert!(f.read(|p| p.accept_state().collision_review()));
    f.cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(f.checks.sent().len(), 1);
    draw(&mut f);
    let answer = f.read(|p| p.chrome.answer.clone());
    f.cx.update(|window, cx| window.focus(&answer, cx));
    f.cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(
        f.checks.sent().last().map(String::as_str),
        Some(r#"{"op":"review","review":1,"c":"picker","id":2}"#)
    );
}

#[gpui::test]
fn save_name_down_uses_the_grid_row_stride(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","name":"draft.txt","folder":"/d"}"#,
        None,
    );
    let rows = (0..20)
        .map(|index| FILE.replace("notes.txt", &format!("{index:02}.txt")))
        .collect::<Vec<_>>();
    list_rows(&mut f, &rows.join(","), rows.len());
    f.update(|p, cx| p.set_view("grid", cx));
    draw(&mut f);
    let columns = f.update(|p, cx| {
        p.browse
            .listing
            .read(cx)
            .grid_view()
            .layout(crate::grid::Shown::All(rows.len()))
            .columns
    });
    assert!(columns > 1 && columns < rows.len());
    f.cx.simulate_keystrokes("down");
    assert_eq!(f.read(|p| p.listing.cursor), columns);
}

#[gpui::test]
fn shift_enter_returns_only_the_highlighted_folder_when_it_is_marked(cx: &mut TestAppContext) {
    for both in [false, true] {
        let mut f = fixture(
            cx,
            r#"{"folder":"/d","directory":true,"multiple":true}"#,
            None,
        );
        list_rows(&mut f, &format!("{LINK},{FOLDER}"), 2);
        focus_listing(&mut f);
        f.cx.simulate_keystrokes("space");
        f.checks.say(Line::Reply(
            r#"{"t":"picker","id":1,"op":"mark","ok":true,"marks":[{"path":"/d/link","bytes":0}]}"#
                .into(),
        ));
        f.settle(|f| f.read(|p| p.marks.len() == 1));
        if both {
            f.cx.simulate_keystrokes("down space");
            f.checks.say(Line::Reply(r#"{"t":"picker","id":2,"op":"mark","ok":true,"marks":[{"path":"/d/link","bytes":0},{"path":"/d/sub","bytes":0}]}"#.into()));
            f.settle(|f| f.read(|p| p.marks.len() == 2));
            f.cx.simulate_keystrokes("up");
        }
        assert_eq!(f.checks.sent().len(), 1 + usize::from(both));
        f.cx.simulate_keystrokes("shift-enter");
        let id = 2 + usize::from(both);
        assert_eq!(
            f.checks.sent().last(),
            Some(&format!(
                r#"{{"op":"select","paths":["/d/link"],"directory":true,"c":"picker","id":{id}}}"#
            ))
        );
        f.checks.say(Line::Reply(format!(
            r#"{{"t":"picker","id":{id},"op":"select","ok":true,"marks":[{{"path":"/d/link","bytes":0}}]}}"#
        )));
        f.settle(|f| f.read(|p| p.answered()));
        assert_eq!(
            f.written().as_deref(),
            Some(r#"{"response":0,"uris":["file:///d/link"],"filter":-1}"#)
        );
    }
}

#[gpui::test]
fn shift_enter_keeps_open_and_save_row_activation(cx: &mut TestAppContext) {
    let mut open = fixture(cx, r#"{"folder":"/d"}"#, None);
    list_rows(&mut open, FILE, 1);
    focus_listing(&mut open);
    open.cx.simulate_keystrokes("shift-enter");
    assert_eq!(
        open.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/notes.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ]
    );

    let mut save = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    list_rows(&mut save, FILE, 1);
    focus_listing(&mut save);
    save.cx.simulate_keystrokes("shift-enter");
    assert_eq!(save.read(|p| p.listing.save_name.clone()), "notes.txt");
}

pub(super) fn commit_path(f: &mut Fixture, path: &str) {
    focus_listing(f);
    f.cx.simulate_keystrokes("ctrl-l");
    let view = f.update(|p, cx| p.browse.path_view(cx));
    f.cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            assert!(view.holds_keyboard(window));
            view.entry.begin(path);
            view.commit(cx);
        });
    });
    f.cx.run_until_parked();
    assert_eq!(f.read(|p| p.browse.route.asked.clone()), path);
}

#[gpui::test]
fn enter_chords_wait_for_the_peeked_folder(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d","directory":true}"#, None);
    list_rows(&mut f, LINK, 1);
    commit_path(&mut f, "/other");

    f.cx.simulate_keystrokes("ctrl-enter");
    focus_listing(&mut f);
    f.cx.simulate_keystrokes("shift-enter");
    assert!(f.checks.sent().is_empty());

    f.listing.say(Line::Reply(
        r#"{"t":"peeked","path":"/other","first":0,"mode":16877,"n":0,"rows":[]}"#.into(),
    ));
    f.settle(|f| f.read(|p| p.listing.location == "/other"));
    landed(&mut f, "/other");
    f.cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(
        f.checks.sent(),
        [r#"{"op":"mark","path":"/other","directory":true,"multiple":false,"c":"picker","id":1}"#]
    );
}

#[gpui::test]
fn enter_chords_wait_for_the_located_file(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let other = FILE.replace("notes.txt", "other.txt");
    list_rows(&mut f, &format!("{FILE},{other}"), 2);
    commit_path(&mut f, "/d/other.txt");
    f.listing.say(Line::Reply(
        r#"{"t":"peeked","path":"/d/other.txt","first":0,"failed":true,"mode":33188,"n":0,"rows":[]}"#.into(),
    ));
    f.settle(|f| {
        f.read(|p| p.browse.route.asked.is_empty() && p.browse.route.leaf == "/d/other.txt")
    });
    focus_listing(&mut f);
    f.cx.simulate_keystrokes("ctrl-enter shift-enter");
    assert!(f.checks.sent().is_empty());

    f.listing.say(Line::Reply(
        r#"{"t":"located","directory":"/d","path":"/d/other.txt","index":1}"#.into(),
    ));
    f.cx.run_until_parked();
    assert_eq!(
        f.checks.sent(),
        [
            r#"{"op":"mark","path":"/d/other.txt","directory":false,"multiple":false,"c":"picker","id":1}"#
        ]
    );
}

#[gpui::test]
fn enter_chords_wait_for_new_folder_after_the_card_closes(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"draft.txt"}"#,
        None,
    );
    list_rows(&mut f, FILE, 1);
    f.checks.say(Line::Reply(
        r#"{"t":"picker","id":1,"op":"save","ok":true,"review":1,"path":"/d/draft.txt","collision":false}"#.into(),
    ));
    f.settle(|f| f.read(|p| p.accept_state().save_ready()));
    let button = f.cx.debug_bounds("picker-new-folder").unwrap().center();
    f.cx.simulate_click(button, Modifiers::none());
    f.cx.simulate_keystrokes("enter escape");
    f.settle(|f| f.read(|p| p.chrome.folder.is_none() && p.folder_busy()));
    let cancel = f.read(|p| p.chrome.cancel.clone());
    assert!(f.cx.update(|window, _| cancel.is_focused(window)));
    let pending = f.checks.sent();
    assert_eq!(pending.len(), 2);
    assert!(pending[1].contains(r#""c":"mkdir""#));

    f.cx.simulate_keystrokes("ctrl-enter");
    focus_listing(&mut f);
    f.cx.simulate_keystrokes("shift-enter");
    assert_eq!(f.checks.sent(), pending);
    assert_eq!(f.read(|p| p.listing.save_name.clone()), "draft.txt");

    f.checks.say(Line::Reply(
        r#"{"t":"error","where":"mkdir","msg":"Already exists"}"#.into(),
    ));
    f.settle(|f| f.read(|p| !p.folder_busy()));
    f.cx.simulate_keystrokes("ctrl-enter");
    assert_eq!(
        f.checks.sent().last().map(String::as_str),
        Some(r#"{"op":"review","review":1,"c":"picker","id":2}"#)
    );
}
