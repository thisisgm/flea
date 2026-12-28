//! Trash opened while the sidebar's Empty Trash still deletes: it has listed nothing yet, so nothing counts it.
use super::{click, click_card, click_empty, opened_menu, read, reply, row, settle};
use crate::{backend::Event, g2::trash_browser::pane::TrashPane, state::Shell};
use flea::{
    jsondoc::{self, Json},
    ui_logic_rail_places::rail::Kind,
};
use gpui::{Entity, MouseButton, TestAppContext, VisualTestContext};

const EMPTY: &str = r#""total":0,"start":0,"present":[],"rows":[]"#;
const ONE: &str = r#""total":1,"start":0,"present":["trash:///a"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6}]"#;
const TWO: &str = r#""total":2,"start":0,"present":["trash:///b"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6},{"uri":"trash:///b","original":"/files/b.txt","identity":"b","size":6}]"#;
const DELETED: &str = r#""done":1,"failed":0"#;
const UNCOUNTED: [&str; 3] = [""; 3];

fn pane(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<TrashPane> {
    shell.read_with(cx, |shell, _| shell.trash.as_ref().unwrap().pane.clone())
}

/// The strip, the status bar of the focused Trash and the `countText` scripts read.
fn counts(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> [String; 3] {
    let pane = pane(shell, cx);
    let (strip, focused) = pane.update_in(cx, |pane, window, _| {
        let strip = pane.strip_count(window).map(|text| text.to_string());
        (strip.unwrap_or_default(), pane.focus.is_focused(window))
    });
    assert!(focused, "Trash has the keys");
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
    click_empty(shell, cx);
    let review = r#""all":true,"token":5,"count":1,"bytes":13"#;
    reply(shell, cx, "prepare", review);
    click_card(shell, cx, "danger");
    let (_, at) = row(shell, cx, Kind::Trash);
    click(cx, at, MouseButton::Left);
    pane(shell, cx).read_with(cx, |pane, _| {
        let view = pane.view();
        assert!(view.opened && view.operation_active, "Trash opened over it");
        assert_eq!(view.pending_op, "delete");
    });
    uncounted(shell, cx, "the delete is still out");
}

/// The request in flight is refused, and its error stands once Reading Trash has had its minimum.
fn refused(shell: &Entity<Shell>, cx: &mut VisualTestContext, op: &str) {
    shell.update_in(cx, |shell, window, cx| {
        let view = shell.trash.as_ref().unwrap().pane.read(cx).view();
        assert_eq!(view.pending_op, op);
        let id = view.request_id;
        let line = format!(
            r#"{{"t":"trashbrowse","id":{id},"op":"{op}","ok":false,"error":"gio failed"}}"#
        );
        shell.receive(0, Event::TrashLine(line), window, cx);
    });
    settle(cx);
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
    reply(shell, cx, "summary", r#""bytes":0,"partial":false"#);
    settle(cx);
}

#[gpui::test]
fn trash_opened_during_a_refused_sidebar_delete_counts_nothing(cx: &mut TestAppContext) {
    let (shell, cx) = opened_menu(cx);
    open_during_delete(&shell, cx);
    refused(&shell, cx, "delete");
    uncounted(&shell, cx, "over the refused delete");
    refresh(&shell, cx);
    refused(&shell, cx, "list");
    uncounted(&shell, cx, "over the first list, refused too");
    refresh(&shell, cx);
    listed(&shell, cx, ONE);
    counted(&shell, cx, "1 item", "1 of 1 selected");
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn trash_opened_during_a_sidebar_delete_counts_only_a_settled_list(cx: &mut TestAppContext) {
    for (list, words, bar) in [
        (EMPTY, "0 items", "0 items"),
        (ONE, "1 item", "1 of 1 selected"),
    ] {
        for refuse in [false, true] {
            let (shell, cx) = opened_menu(cx);
            open_during_delete(&shell, cx);
            reply(&shell, cx, "delete", DELETED);
            if refuse {
                refused(&shell, cx, "list");
                uncounted(&shell, cx, "over the refused first list");
                refresh(&shell, cx);
            }
            listed(&shell, cx, list);
            counted(&shell, cx, words, bar);
            refresh(&shell, cx);
            refused(&shell, cx, "list");
            counted(&shell, cx, words, bar);
            shell.update(cx, |shell, _| shell.stop_for_app_quit());
        }
    }
}

/// The first list selects its first item only when the delete left no failed item marked.
#[gpui::test]
fn a_sidebar_delete_keeps_its_failed_item_marked_in_the_first_list(cx: &mut TestAppContext) {
    let (shell, cx) = opened_menu(cx);
    open_during_delete(&shell, cx);
    let failed = r#""done":1,"failed":1,"failures":[{"uri":"trash:///b","name":"b.txt","identity":"b","error":"busy"}]"#;
    reply(&shell, cx, "delete", failed);
    listed(&shell, cx, TWO);
    counted(&shell, cx, "2 items", "1 of 2 selected");
    pane(&shell, cx).read_with(cx, |pane, _| {
        let marked = ["trash:///a", "trash:///b"].map(|uri| pane.view().is_selected(uri));
        assert_eq!(marked, [false, true], "the failed item stays marked");
    });
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

/// What an earlier opening listed is no count for this one, whether it was empty or not.
#[gpui::test]
fn a_sidebar_delete_forgets_what_an_earlier_opening_counted(cx: &mut TestAppContext) {
    for list in [EMPTY, ONE] {
        let (shell, cx) = opened_menu(cx);
        cx.simulate_keystrokes("escape");
        settle(cx);
        let (_, at) = row(&shell, cx, Kind::Trash);
        click(cx, at, MouseButton::Left);
        reply(&shell, cx, "list", list);
        reply(&shell, cx, "summary", r#""bytes":0,"partial":false"#);
        if list == EMPTY {
            counted(&shell, cx, "0 items", "0 items");
        } else {
            counted(&shell, cx, "1 item", "1 of 1 selected");
        }
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!shell.read_with(cx, |shell, cx| shell.trash_opened(cx)));
        reply(&shell, cx, "cancel", r#""cancelled":true"#);
        shell.update(cx, |shell, cx| shell.rail_trash_count(1, cx));
        settle(cx);
        click(cx, at, MouseButton::Right);
        open_during_delete(&shell, cx);
        reply(&shell, cx, "delete", DELETED);
        listed(&shell, cx, EMPTY);
        counted(&shell, cx, "0 items", "0 items");
        shell.update(cx, |shell, _| shell.stop_for_app_quit());
    }
}
