//! Empty Trash button states and confirmation in the mounted pane.
use super::*;

#[test]
fn empty_trash_button_has_every_state() {
    let mut cx = real_cx();
    let (window, calls) = opened(&mut cx, &[row("old-draft.txt", None)]);
    let ink = ink();
    window
        .update(&mut cx, |pane, _, cx| {
            let rest = pane.button_look();
            assert_eq!(
                (rest.frame, rest.wash, rest.label, rest.opacity),
                (ink.muted_frame, None, ink.foreground, 1.),
                "trash: rest"
            );
            pane.button = Button {
                hover: true,
                pressed: false,
            };
            assert_eq!(
                pane.button_look().wash,
                Some(ink.foreground.opacity(HOVER)),
                "trash-strip-hover: the 8% wash, label still foreground"
            );
            pane.button = Button {
                hover: true,
                pressed: true,
            };
            assert_eq!(
                pane.button_look().wash,
                Some(ink.foreground.opacity(PRESS)),
                "pressed: Buttons.js 14%"
            );
            pane.button = Button::default();
            pane.focus_strip(true, cx);
            let focus = pane.button_look();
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
        .update(&mut cx, |pane, _, cx| {
            pane.card_answered(Some(4), cx);
            let busy = pane.button_look();
            assert_eq!(
                (busy.opacity, busy.label, busy.frame),
                (0.55, ink.foreground, ink.muted_frame),
                "trash-emptying: dimmed in place, label foreground"
            );
            assert_eq!(
                flea::ui_logic_trash_browser::words::strip_count(
                    &pane.catalog,
                    pane.view().total,
                    pane.view().bytes
                ),
                "1 item · 13 B",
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
        .update(&mut cx, |pane, _, _| {
            assert_eq!(
                pane.button_look().opacity,
                0.55,
                "an empty Trash keeps Empty Trash… dimmed in place"
            );
            assert!(!pane.empty_available());
        })
        .unwrap();
    assert!(calls
        .borrow()
        .iter()
        .any(|call| matches!(call, Call::Result(text, false) if text == "Deleted 1 of 1 item")));
}
