//! Trash opened while the sidebar's Empty Trash still deletes: it has listed nothing yet, so nothing counts it.
use super::{click, click_card, click_empty, opened_menu, read, reply, row, settle};
use crate::{
    backend::Event, g2::trash_browser::pane::TrashPane, state::Shell,
    window::dispatch::test_shell::sent,
};
use flea::{
    jsondoc::{self, Json},
    ui_logic_rail_places::rail::Kind,
    ui_logic_status_feedback::status::Hint,
};
use gpui::{Entity, MouseButton, TestAppContext, VisualTestContext};

const EMPTY: &str = r#""total":0,"start":0,"present":[],"rows":[]"#;
const ONE: &str = r#""total":1,"start":0,"present":["trash:///a"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6}]"#;
const TWO: &str = r#""total":2,"start":0,"present":["trash:///b"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6},{"uri":"trash:///b","original":"/files/b.txt","identity":"b","size":6}]"#;
const DELETED: &str = r#""done":1,"failed":0"#;
const SUMMED: &str = r#""bytes":0,"partial":false"#;
/// Items in a Trash several windows long.
const LONG: usize = 200;
const UNCOUNTED: [&str; 3] = [""; 3];

fn pane(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<TrashPane> {
    shell.read_with(cx, |shell, _| shell.trash.as_ref().unwrap().pane.clone())
}

/// The strip, the status bar of the focused Trash and the `countText` scripts read.
fn counts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [String; 3] {
    let focused = pane(shell, cx).update_in(cx, |pane, window, _| pane.focus.is_focused(window));
    assert!(focused, "Trash has the keys");
    drawn_counts(shell, cx)
}

/// The same three while the review card over Trash has the keys.
fn drawn_counts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [String; 3] {
    let strip = pane(shell, cx).update_in(cx, |pane, window, _| {
        let strip = pane.strip_count(window).map(|text| text.to_string());
        strip.unwrap_or_default()
    });
    let footer = shell.read_with(cx, |shell, cx| {
        assert!(shell.slots.covers[0].is_some(), "Trash is drawn");
        let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
        footer.counts_text.text()
    });
    let state = jsondoc::parse(&read(shell, cx, "trashState", &[])).unwrap();
    let script = state.get("countText").and_then(Json::as_str).unwrap();
    [strip, footer, script.into()]
}

fn uncounted(shell: &Entity<Shell>, cx: &mut VisualTestContext, when: &str) {
    assert_eq!(counts(shell, cx), UNCOUNTED, "{when}");
}

fn counted(shell: &Entity<Shell>, cx: &mut VisualTestContext, words: &str, bar: &str) {
    let [strip, footer, script] = counts(shell, cx);
    assert!(strip.starts_with(words), "the strip says {strip}");
    assert_eq!(footer, bar, "the status bar");
    assert_eq!(script, strip, "scripts read the strip");
}

/// Trash opened from its sidebar row while the Empty Trash confirmed there still waits for its delete.
fn open_during_delete(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    confirm_delete(shell, cx);
    open_over_delete(shell, cx);
}

fn confirm_delete(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    click_empty(shell, cx);
    let review = r#""all":true,"token":5,"count":1,"bytes":13"#;
    reply(shell, cx, "prepare", review);
    click_card(shell, cx, "danger");
}

fn open_over_delete(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let (_, at) = row(shell, cx, Kind::Trash);
    click(cx, at, MouseButton::Left);
    pane(shell, cx).read_with(cx, |pane, _| {
        let view = pane.view();
        assert!(view.opened && view.operation_active, "Trash opened over it");
        assert_eq!(view.pending_op, "delete");
    });
    uncounted(shell, cx, "the delete is still out");
}

/// Trash opened from its sidebar row, with this first list settled.
fn open_settled(shell: &Entity<Shell>, cx: &mut VisualTestContext, list: Option<&str>) {
    cx.simulate_keystrokes("escape");
    settle(cx);
    sent();
    let (_, at) = row(shell, cx, Kind::Trash);
    click(cx, at, MouseButton::Left);
    match list {
        Some(list) => reply(shell, cx, "list", list),
        None => serve(shell, cx, "list"),
    }
    reply(shell, cx, "summary", SUMMED);
}

/// The long Trash answers the rows the request in flight asked for.
fn serve(shell: &Entity<Shell>, cx: &mut VisualTestContext, op: &str) {
    let asked = format!(r#""op":"{op}""#);
    let line = sent().into_iter().rfind(|line| line.contains(&asked));
    let request = jsondoc::parse(&line.expect("a request for rows")).unwrap();
    let number = |name: &str| request.get(name).and_then(Json::as_f64).unwrap() as usize;
    let start = number("start");
    let rows = (start..LONG.min(start + number("count")))
        .map(|at| {
            format!(r#"{{"uri":"trash:///{at}","original":"/files/{at}","identity":"{at}"}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let list = format!(r#""total":{LONG},"start":{start},"present":[],"rows":[{rows}]"#);
    reply(shell, cx, op, &list);
}

/// Trash, just closed, opens again while an Empty Trash confirmed in the sidebar deletes.
fn reopen_during_delete(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    menu_after_close(shell, cx);
    open_during_delete(shell, cx);
}

/// The close is acknowledged and the sidebar's Trash menu opens.
fn menu_after_close(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    settle(cx);
    assert!(!shell.read_with(cx, |shell, cx| shell.trash_opened(cx)));
    reply(shell, cx, "cancel", r#""cancelled":true"#);
    shell.update(cx, |shell, cx| shell.rail_trash_count(1, cx));
    settle(cx);
    let (_, at) = row(shell, cx, Kind::Trash);
    click(cx, at, MouseButton::Right);
}

/// An error with one line of detail stands under the folder and under Trash. A review card ends them.
fn stand_errors(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| {
        shell.status_messages(cx, |line, now| {
            line.say("Failed", true, "busy", Hint::None, now)
        });
        let messages = shell.trash.as_ref().unwrap().messages.clone();
        messages.update(cx, |line, cx| {
            line.update(cx, |line, now| {
                line.say("Failed", true, "busy", Hint::None, now)
            })
        });
    });
}

/// The request in flight is refused, as stale when the Trash changed after its review.
fn refuse(shell: &Entity<Shell>, cx: &mut VisualTestContext, op: &str, stale: bool) {
    shell.update_in(cx, |shell, window, cx| {
        let view = shell.trash.as_ref().unwrap().pane.read(cx).view();
        assert_eq!(view.pending_op, op);
        let id = view.request_id;
        let line = format!(
            r#"{{"t":"trashbrowse","id":{id},"op":"{op}","ok":false,"stale":{stale},"error":"gio failed"}}"#
        );
        shell.receive(0, Event::TrashLine(line), window, cx);
    });
    settle(cx);
}

/// The refusal's error stands once Reading Trash has had its minimum.
fn refused(shell: &Entity<Shell>, cx: &mut VisualTestContext, op: &str) {
    refuse(shell, cx, op, false);
    settle(cx);
    pane(shell, cx).read_with(cx, |pane, _| {
        assert!(!pane.presentation_loading, "the read is over");
        let error = pane.view().error_text.as_deref();
        assert_eq!(error, Some("gio failed"), "the error stands");
    });
}

fn refresh(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    pane(shell, cx).update(cx, |pane, cx| {
        pane.host.view.refresh();
        pane.pump(cx);
    });
    settle(cx);
}

/// The list in flight and its summary land; only then may anything count.
fn listed(shell: &Entity<Shell>, cx: &mut VisualTestContext, list: &str) {
    uncounted(shell, cx, "the first list is still out");
    reply(shell, cx, "list", list);
    uncounted(shell, cx, "the summary is still out");
    reply(shell, cx, "summary", SUMMED);
    settle(cx);
}

#[gpui::test]
fn trash_opened_during_a_refused_sidebar_delete_counts_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened_menu(cx);
    open_during_delete(&shell, &mut cx);
    refused(&shell, &mut cx, "delete");
    uncounted(&shell, &mut cx, "over the refused delete");
    refresh(&shell, &mut cx);
    refused(&shell, &mut cx, "list");
    uncounted(&shell, &mut cx, "over the first list, refused too");
    refresh(&shell, &mut cx);
    listed(&shell, &mut cx, ONE);
    counted(&shell, &mut cx, "1 item", "1 of 1 selected");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn trash_opened_during_a_sidebar_delete_counts_only_a_settled_list(cx: &mut TestAppContext) {
    for (list, words, bar) in [
        (EMPTY, "0 items", "0 items"),
        (ONE, "1 item", "1 of 1 selected"),
    ] {
        for refuse in [false, true] {
            let (shell, mut cx) = opened_menu(cx);
            open_during_delete(&shell, &mut cx);
            reply(&shell, &mut cx, "delete", DELETED);
            if refuse {
                refused(&shell, &mut cx, "list");
                uncounted(&shell, &mut cx, "over the refused first list");
                refresh(&shell, &mut cx);
            }
            listed(&shell, &mut cx, list);
            counted(&shell, &mut cx, words, bar);
            refresh(&shell, &mut cx);
            refused(&shell, &mut cx, "list");
            counted(&shell, &mut cx, words, bar);
            shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

/// The first list selects its first item only when the delete left no failed item marked.
#[gpui::test]
fn a_sidebar_delete_keeps_its_failed_item_marked_in_the_first_list(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened_menu(cx);
    open_during_delete(&shell, &mut cx);
    let failed = r#""done":1,"failed":1,"failures":[{"uri":"trash:///b","name":"b.txt","identity":"b","error":"busy"}]"#;
    reply(&shell, &mut cx, "delete", failed);
    listed(&shell, &mut cx, TWO);
    counted(&shell, &mut cx, "2 items", "1 of 2 selected");
    pane(&shell, &mut cx).read_with(&cx, |pane, _| {
        let marked = ["trash:///a", "trash:///b"].map(|uri| pane.view().is_selected(uri));
        assert_eq!(marked, [false, true], "the failed item stays marked");
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

/// What an earlier opening listed is no count for this one, whether it was empty or not.
#[gpui::test]
fn a_sidebar_delete_forgets_what_an_earlier_opening_counted(cx: &mut TestAppContext) {
    for list in [EMPTY, ONE] {
        let (shell, mut cx) = opened_menu(cx);
        open_settled(&shell, &mut cx, Some(list));
        if list == EMPTY {
            counted(&shell, &mut cx, "0 items", "0 items");
        } else {
            counted(&shell, &mut cx, "1 item", "1 of 1 selected");
        }
        cx.simulate_keystrokes("escape");
        reopen_during_delete(&shell, &mut cx);
        reply(&shell, &mut cx, "delete", DELETED);
        listed(&shell, &mut cx, EMPTY);
        counted(&shell, &mut cx, "0 items", "0 items");
        shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
    }
}

/// An earlier opening left the list scrolled: the one item left is drawn from the top, not hidden above that scroll.
/// Errors already stand under the folder and under Trash, so the new one resizes nothing and cannot reset the scroll.
#[gpui::test]
fn a_sidebar_delete_draws_its_failed_item_after_a_scrolled_opening(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened_menu(cx);
    stand_errors(&shell, &mut cx);
    open_settled(&shell, &mut cx, None);
    let trash = pane(&shell, &mut cx);
    let height = trash.read_with(&cx, |pane, _| pane.view().height);
    trash.update(&mut cx, |pane, cx| pane.wheel(10. * pane.board().row_h, cx));
    settle(&mut cx);
    trash.read_with(&cx, |pane, _| {
        assert_eq!(pane.view().scroll_y, 10. * pane.board().row_h);
        assert!(!pane.view().busy(), "the scroll has settled");
        assert!(!pane.paint.borrow().painted.contains(&0));
    });
    click_card(&shell, &mut cx, "back");
    menu_after_close(&shell, &mut cx);
    confirm_delete(&shell, &mut cx);
    stand_errors(&shell, &mut cx);
    settle(&mut cx);
    open_over_delete(&shell, &mut cx);
    let failed = r#""done":199,"failed":1,"failures":[{"uri":"trash:///a","name":"a.txt","identity":"a","error":"busy"}]"#;
    reply(&shell, &mut cx, "delete", failed);
    listed(&shell, &mut cx, ONE);
    counted(&shell, &mut cx, "1 item", "1 of 1 selected");
    trash.read_with(&cx, |pane, _| {
        assert_eq!(pane.view().height, height, "the list kept its height");
        let paint = pane.paint.borrow();
        assert_eq!(paint.painted, [0], "the failed item is drawn");
        assert_eq!(paint.scroll_y, 0., "from the top");
        assert!(pane.view().is_selected("trash:///a"), "and marked");
    });
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

/// Home pressed in an earlier opening still waited for its rows: it chooses nothing in this one.
#[gpui::test]
fn a_sidebar_delete_keeps_its_failed_items_marked_after_an_unanswered_home(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = opened_menu(cx);
    open_settled(&shell, &mut cx, None);
    let trash = pane(&shell, &mut cx);
    cx.simulate_keystrokes("end");
    settle(&mut cx);
    serve(&shell, &mut cx, "window");
    trash.read_with(&cx, |pane, _| {
        assert!(!pane.view().busy(), "End has settled");
        assert!(pane.view().row_at(0).is_none(), "row 0 is not held");
    });
    cx.simulate_keystrokes("home");
    settle(&mut cx);
    trash.read_with(&cx, |pane, _| assert_eq!(pane.view().pending_op, "window"));
    cx.simulate_keystrokes("escape");
    reopen_during_delete(&shell, &mut cx);
    let failed = r#""done":198,"failed":2,"failures":[{"uri":"trash:///a","name":"a.txt","identity":"a","error":"busy"},{"uri":"trash:///b","name":"b.txt","identity":"b","error":"busy"}]"#;
    reply(&shell, &mut cx, "delete", failed);
    let both = r#""present":["trash:///a","trash:///b"]"#;
    listed(
        &shell,
        &mut cx,
        &TWO.replace(r#""present":["trash:///b"]"#, both),
    );
    trash.read_with(&cx, |pane, _| {
        let marked = ["trash:///a", "trash:///b"].map(|uri| pane.view().is_selected(uri));
        assert_eq!(marked, [true, true], "both failed items stay marked");
    });
    counted(&shell, &mut cx, "2 items", "2 of 2 selected");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

/// A delete refused because the Trash changed brings its review back over a Trash that has listed nothing yet.
#[gpui::test]
fn trash_under_a_returned_sidebar_review_is_not_called_empty(cx: &mut TestAppContext) {
    let (shell, mut cx) = opened_menu(cx);
    open_during_delete(&shell, &mut cx);
    refuse(&shell, &mut cx, "delete", true);
    let review = r#""all":true,"token":6,"count":2,"bytes":26"#;
    reply(&shell, &mut cx, "prepare", review);
    assert!(!read(&shell, &mut cx, "trashControlCentre", &["danger"]).is_empty());
    let trash = pane(&shell, &mut cx);
    let line = |cx: &mut VisualTestContext, key: &str, when: &str| {
        trash.read_with(cx, |pane, _| {
            assert!(!pane.presentation_loading, "{when}");
            let said = Some((pane.catalog.tr(key), false));
            assert_eq!(pane.empty_line(), said, "{when}");
        });
    };
    trash.read_with(&cx, |pane, _| {
        assert!(!pane.view().busy(), "the card waits")
    });
    line(&mut cx, "trash.reading", "behind the card");
    assert_eq!(drawn_counts(&shell, &mut cx), UNCOUNTED, "behind the card");
    click_card(&shell, &mut cx, "cancel");
    reply(&shell, &mut cx, "cancel", r#""cancelled":true"#);
    listed(&shell, &mut cx, EMPTY);
    line(&mut cx, "trash.is_empty", "once a list has settled");
    counted(&shell, &mut cx, "0 items", "0 items");
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
