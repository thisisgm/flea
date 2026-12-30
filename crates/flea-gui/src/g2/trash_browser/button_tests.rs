//! Restore and Empty Trash actions in the mounted pane.
use super::*;

#[test]
fn restore_click_follows_the_painted_selection_and_never_empties_trash() {
    use gpui::{Modifiers, MouseButton, VisualTestContext};
    let mut cx = real_cx();
    let (window, calls) = opened(&mut cx, &[row("first", None), row("second", None)]);
    let mut visual = VisualTestContext::from_window(window.into(), &cx);
    visual.run_until_parked_with_frame();
    let restore = visual.debug_bounds("trash-restore").unwrap();
    let empty = visual.debug_bounds("trash-empty").unwrap();
    assert!(restore.right() < empty.left());
    assert_eq!(restore.size.height, empty.size.height);
    assert_eq!(restore.top(), empty.top());
    let at = restore.center();
    visual.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    window
        .update(&mut cx, |pane, _, cx| pane.click_row(1, false, cx))
        .unwrap();
    visual.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert!(!sent(&calls)
        .iter()
        .any(|line| line.contains(r#""op":"restore""#)));
    visual.simulate_click(at, Modifiers::none());
    visual.simulate_click(at, Modifiers::none());
    let requests = sent(&calls);
    let mut restore = requests
        .iter()
        .filter(|line| line.contains(r#""op":"restore""#));
    let request = restore.next().unwrap();
    assert!(request.contains(r#""all":false"#));
    assert!(request.contains(r#""uris":["trash:///second"]"#));
    assert!(request.contains(r#""identities":["id-second"]"#));
    assert!(restore.next().is_none());
    assert!(!requests
        .iter()
        .any(|line| line.contains(r#""op":"prepare""#)));
}

#[test]
fn restore_losing_its_selection_returns_focus_to_the_list() {
    let mut cx = real_cx();
    let (window, calls) = opened(&mut cx, &[row("draft", None)]);
    let mut visual = gpui::VisualTestContext::from_window(window.into(), &cx);
    visual.run_until_parked_with_frame();
    assert!(visual.debug_bounds("trash-restore").is_some());
    window
        .update(&mut cx, |pane, _, cx| {
            pane.focus_restore(cx);
            assert!(pane.on_restore());
            pane.action("toggleSelect", false, cx);
            assert!(!pane.restore_available());
            assert!(!pane.view().strip_focus);
            pane.action("activate", false, cx);
        })
        .unwrap();
    assert!(!sent(&calls)
        .iter()
        .any(|line| line.contains(r#""op":"prepare""#) || line.contains(r#""op":"restore""#)));
}

#[test]
fn a_narrow_strip_drops_restore_without_transferring_focus_to_empty() {
    let mut cx = real_cx();
    let (window, calls) = opened(&mut cx, &[row("draft", None)]);
    let mut visual = gpui::VisualTestContext::from_window(window.into(), &cx);
    visual.run_until_parked_with_frame();
    assert!(visual.debug_bounds("trash-restore").is_some());
    window
        .update(&mut cx, |pane, _, cx| {
            pane.focus_restore(cx);
            pane.resize(200., 646., cx);
            cx.notify();
        })
        .unwrap();
    visual.run_until_parked_with_frame();
    assert!(visual.debug_bounds("trash-restore").is_none());
    window
        .update(&mut cx, |pane, _, cx| {
            assert!(!pane.view().strip_focus);
            assert!(pane.paint.borrow().edge);
            pane.action("menu", false, cx);
        })
        .unwrap();
    assert!(
        matches!(calls.borrow().last(), Some(Call::Menu(ids, _)) if *ids == ["restoreTrashSelection"])
    );
}

#[test]
fn empty_trash_button_has_every_state() {
    let mut cx = real_cx();
    let (window, calls) = opened(&mut cx, &[row("old-draft.txt", None)]);
    let ink = ink();
    window
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    window
        .update(&mut cx, |pane, window, cx| {
            let rest = pane.button_look(window, cx);
            assert_eq!(
                (rest.frame, rest.wash, rest.label, rest.enabled),
                (ink.muted_frame, None, ink.foreground, true),
                "trash: rest"
            );
            pane.button = Button {
                hover: true,
                pressed: false,
            };
            assert_eq!(
                pane.button_look(window, cx).wash,
                Some(ink.foreground.opacity(HOVER)),
                "trash-strip-hover: the 8% wash, label still foreground"
            );
            pane.button = Button {
                hover: true,
                pressed: true,
            };
            assert_eq!(
                pane.button_look(window, cx).wash,
                Some(ink.foreground.opacity(PRESS)),
                "pressed: Buttons.js 14%"
            );
            pane.button = Button::default();
            pane.focus_strip(true, cx);
            let focus = pane.button_look(window, cx);
            assert_eq!(
                (focus.frame, focus.wash),
                (ink.foreground, None),
                "trash-strip-focus: the foreground ring, no wash"
            );
            assert!(
                !pane.paint.borrow().edge && pane.paint.borrow().line(0).unwrap().marked,
                "the row keeps its plate and drops the edge"
            );
            pane.action("activate", false, cx);
        })
        .unwrap();
    assert!(
        sent(&calls)
            .last()
            .unwrap()
            .contains(r#""emptyTrash":true"#),
        "Return on the focused button reviews Empty Trash"
    );
    answer(
        &mut cx,
        window,
        &calls,
        "prepare",
        r#","token":4,"all":true,"count":1,"bytes":13,"partial":false"#,
    );
    let card = calls
        .borrow()
        .iter()
        .rev()
        .find_map(|call| match call {
            Call::Card(Some(card)) => Some(card.clone()),
            _ => None,
        })
        .expect("op1 gets one card");
    assert_eq!(
        (
            card.title.as_str(),
            card.body.as_str(),
            card.confirm.as_str(),
            card.cancel.as_str(),
            card.token
        ),
        (
            "Empty Trash?",
            "1 item, 13 B. This deletes it from disk. This cannot be undone.",
            "Empty Trash",
            "Cancel",
            4
        )
    );
    window
        .update(&mut cx, |pane, window, cx| {
            pane.card_answered(Some(4), cx);
            let busy = pane.button_look(window, cx);
            assert_eq!(
                (busy.enabled, busy.label, busy.frame),
                (false, ink.controls.disabled_ink, ink.muted_frame),
                "trash-emptying: dimmed in place, label foreground"
            );
            assert_eq!(
                flea::ui_logic_trash_browser::words::strip_count(
                    &pane.catalog,
                    pane.view().total,
                    pane.view().bytes
                ),
                "1 item \u{b7} 13 B",
                "the strip keeps its count while it runs"
            );
            pane.empty_pressed(cx);
        })
        .unwrap();
    assert!(
        sent(&calls).last().unwrap().contains(r#""op":"delete""#),
        "a press while emptying sends nothing more"
    );
    assert_eq!(
        calls
            .borrow()
            .iter()
            .filter(|call| matches!(call, Call::Card(Some(_))))
            .count(),
        1,
        "no second confirmation"
    );
    answer(
        &mut cx,
        window,
        &calls,
        "delete",
        r#","done":1,"failed":0,"failures":[]"#,
    );
    answer(&mut cx, window, &calls, "list", &listed(&[]));
    window
        .update(&mut cx, |pane, window, cx| {
            assert!(
                !pane.button_look(window, cx).enabled,
                "an empty Trash keeps Empty Trash dimmed in place"
            );
            assert!(!pane.empty_available());
        })
        .unwrap();
    assert!(calls
        .borrow()
        .iter()
        .any(|call| matches!(call, Call::Result(text, false) if text == "Deleted 1 of 1 item")));
}
