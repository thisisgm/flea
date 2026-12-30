use super::super::{
    menudeliver_tests, menus_tests,
    preview_tests::{answer, close, file, opened, sent, token, Lines},
};
use super::{far_listing, menu, reply, token_of};
use crate::state::Shell;
use gpui::{Entity, VisualTestContext};

fn unheld_selection(shell: &Entity<Shell>, cx: &mut VisualTestContext, requests: &mut Lines) {
    let far = far_listing(shell, cx, requests);
    shell.update(cx, |shell, _| {
        let pane = shell.panes[0].as_mut().unwrap();
        pane.pane.held = std::rc::Rc::new(crate::pane::Held {
            listing: pane.pane.held.listing,
            total: pane.pane.held.total,
            start: far,
            rows: vec![file("notes-a.txt", "text-plain")],
        });
        assert!(pane.pane.held.row(0).is_none());
        *pane.selected = vec![0, far];
        pane.pane.cursor = far;
        pane.pane.scroll_y = far as f32 * pane.pane.row_height();
    });
}

fn assert_unheld_subject(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    requests: &mut Lines,
    expected_hidden: bool,
) {
    let asked = sent(requests, "compare");
    assert_eq!(asked.len(), 1);
    answer(
        shell,
        cx,
        format!(
            r#"{{"t":"compare","token":{},"state":"identical","patch":""}}"#,
            token(&asked[0])
        ),
    );
    shell.read_with(cx, |shell, cx| {
        let view = shell.quick_look.as_ref().unwrap().view.read(cx);
        let subject = view.subject().unwrap();
        assert_eq!(subject.name.as_str(), "quiet.txt");
        assert_eq!(subject.hidden, expected_hidden);
    });
    close(shell, cx);
}

const HIDDEN_PAIR: &str =
    r#""action":"compare","paths":["/files/quiet.txt","/files/notes-a.txt"],"ruleHidden":true"#;
const PLAIN_PAIR: &str = r#""action":"compare","paths":["/files/quiet.txt","/files/notes-a.txt"]"#;

fn assert_quick_look_compare(cx: &mut gpui::TestAppContext, payload: &str, expected_hidden: bool) {
    let (shell, mut cx, mut requests) = opened(cx);
    unheld_selection(&shell, &mut cx, &mut requests);
    assert!(
        cx.update(|window, cx| { shell.update(cx, |shell, cx| shell.open_compare(0, window, cx)) })
    );
    let id = token_of(&menu(&mut requests, "snapshot")[0]);
    reply(
        &shell,
        &mut cx,
        id,
        "snapshot",
        r#""count":2,"kinds":[32768,32768]"#,
    );
    assert_eq!(token_of(&menu(&mut requests, "validate")[0]), id);
    reply(&shell, &mut cx, id, "validate", payload);
    assert_unheld_subject(&shell, &mut cx, &mut requests, expected_hidden);
}

fn assert_menus_compare(cx: &mut gpui::TestAppContext, payload: &str, expected_hidden: bool) {
    let (shell, mut cx, mut requests) = opened(cx);
    unheld_selection(&shell, &mut cx, &mut requests);
    menudeliver_tests::open_menu(&shell, &mut cx, &[32768, 32768]);
    menus_tests::choose(&shell, &mut cx, "compare");
    let id = token_of(&menu(&mut requests, "validate")[0]);
    reply(&shell, &mut cx, id, "validate", payload);
    assert_unheld_subject(&shell, &mut cx, &mut requests, expected_hidden);
}

#[gpui::test]
fn quick_look_compare_shades_an_unheld_rule_hidden_first_row(cx: &mut gpui::TestAppContext) {
    assert_quick_look_compare(cx, HIDDEN_PAIR, true);
}

#[gpui::test]
fn quick_look_compare_keeps_an_unheld_plain_first_row_unshaded(cx: &mut gpui::TestAppContext) {
    assert_quick_look_compare(cx, PLAIN_PAIR, false);
}

#[gpui::test]
fn menus_compare_shades_an_unheld_rule_hidden_first_row(cx: &mut gpui::TestAppContext) {
    assert_menus_compare(cx, HIDDEN_PAIR, true);
}

#[gpui::test]
fn menus_compare_keeps_an_unheld_plain_first_row_unshaded(cx: &mut gpui::TestAppContext) {
    assert_menus_compare(cx, PLAIN_PAIR, false);
}
