//! The mounted Commander shortcuts at the card's narrow and desktop widths.
use super::scroll_tests::{draw, notch};
use super::sheet::Filter;
use super::sheet_keyboard_mounted_tests::{opened, Open};
use super::sheet_view::PAD;
use crate::controls::SegmentedTrack;
use crate::window::user_keys::test_fixture::samples;
use gpui::{px, size, Bounds, Capslock, Keystroke, Modifiers, Pixels};

fn commander(width: f32, height: f32, base: u32) -> Open {
    let mut open = opened(width, height);
    let keyboard = open
        .handle
        .update(&mut open.cx, |root, _, cx| {
            root.shell.read(cx).sheet_keyboard_from(
                "commander",
                false,
                |held: Modifiers, caps: Capslock| {
                    let mut strokes = samples(held, caps)?;
                    strokes.extend(["left", "right", "up", "down"].map(|key| {
                        (
                            Keystroke {
                                key: key.into(),
                                modifiers: held,
                                ..Default::default()
                            },
                            held,
                        )
                    }));
                    Some(strokes)
                },
            )
        })
        .unwrap();
    open.view.update(&mut open.cx, |view, cx| {
        view.typeface = view.typeface.clone().at_base(base);
        view.sheet.set_preset("commander");
        view.sheet.set_keyboard(keyboard);
        cx.notify();
    });
    draw(&mut open.cx);
    open
}

fn bounds(open: &mut Open, id: &'static str) -> Bounds<Pixels> {
    open.cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} mounted"))
}

fn text_width(open: &mut Open, label: &str) -> Pixels {
    open.handle
        .update(&mut open.cx, |_, window, cx| {
            px(SegmentedTrack::label_width(
                label,
                &open.view.read(cx).typeface,
                window,
            ))
        })
        .unwrap()
}

fn filters_fit(open: &mut Open, stacked: bool) {
    let card = bounds(open, "sheet-card");
    let base = bounds(open, "sheet-layer-0");
    let unbound = bounds(open, "sheet-filter-unbound");
    let required = text_width(open, "Unbound") + px(18.);
    assert!(
        unbound.right() <= card.right() - px(PAD) && unbound.size.width >= required,
        "Unbound needs {required:?} inside {card:?}, got {unbound:?}"
    );
    if stacked {
        assert!(unbound.top() >= base.bottom());
        let all = bounds(open, "sheet-filter-all");
        assert_eq!(all.left(), base.left());
        assert_eq!(all.top(), unbound.top());
    } else {
        assert_eq!(unbound.top(), base.top());
    }
}

fn captions_fit(open: &mut Open, query: &str, actions: &[&'static str], stacked: bool) {
    open.view.update(&mut open.cx, |view, cx| {
        view.sheet.typing = true;
        view.sheet.query_changed(query.into());
        cx.notify();
    });
    draw(&mut open.cx);
    let card = bounds(open, "sheet-card");
    let shown = bounds(open, "sheet-shown");
    let mut captions = Vec::new();
    for action in actions {
        let (index, label) = open.view.read_with(&open.cx, |view, _| {
            let sheet = &view.sheet;
            let index = sheet
                .ranked
                .iter()
                .position(|row| row.action == *action)
                .unwrap();
            (index, sheet.ranked[index].label.resolve(&sheet.catalog))
        });
        let wording = bounds(
            open,
            Box::leak(format!("sheet-wording-{index}").into_boxed_str()),
        );
        let button = bounds(
            open,
            Box::leak(format!("sheet-set-{action}").into_boxed_str()),
        );
        let required = text_width(open, &label);
        assert!(
            wording.size.width + px(0.5) >= required,
            "{query}: {label} needs {required:?}, got {wording:?}"
        );
        assert!(
            wording.left() >= card.left() + px(PAD) && wording.right() <= card.right() - px(PAD)
        );
        assert!(wording.top() >= shown.top() && button.bottom() <= shown.bottom());
        if stacked {
            assert!(wording.bottom() <= button.top());
            assert_eq!(wording.right(), button.right());
        } else {
            assert!((wording.center().y - button.center().y).abs() <= px(0.5));
        }
        assert!(
            !captions.contains(&label),
            "{query}: duplicate caption {label}"
        );
        captions.push(label);
    }
}

const PANE: &[&str] = &["focusLeftPane", "focusRightPane", "openInOtherPane"];
const IN_PLACE: &[&str] = &["openInPlace", "closeInPlace"];

#[test]
fn crowded_shortcuts_keeps_unbound_inside_the_card() {
    filters_fit(&mut commander(560., 720., 20), true);
}

#[test]
fn crowded_shortcuts_gives_each_caption_a_full_line() {
    let mut open = commander(560., 720., 20);
    captions_fit(&mut open, "pane", PANE, true);
    open.view.read_with(&open.cx, |view, _| {
        let sheet = &view.sheet;
        let index = sheet
            .ranked
            .iter()
            .position(|row| row.action == "openInOtherPane")
            .unwrap();
        assert_eq!(sheet.result_keys(index), "CTRL + ← / CTRL + →");
    });
    captions_fit(&mut open, "in place", IN_PLACE, true);
    captions_fit(&mut open, "open in", &["openInPlace"], true);
}

#[test]
fn crowded_shortcuts_preserves_the_single_line_layout_when_it_fits() {
    for (width, height, base) in [(1280., 800., 14), (1280., 800., 20), (560., 720., 14)] {
        let mut open = commander(width, height, base);
        filters_fit(&mut open, false);
        captions_fit(&mut open, "pane", PANE, false);
        captions_fit(&mut open, "in place", IN_PLACE, false);
    }
}

#[test]
fn crowded_shortcuts_keeps_navigation_and_row_hits_in_the_viewport() {
    let mut open = commander(560., 720., 20);
    open.cx.simulate_keystrokes("ctrl-f down");
    draw(&mut open.cx);
    let mut previous = 0;
    for key in ["pagedown", "down", "up", "pageup"] {
        open.cx.simulate_keystrokes(key);
        draw(&mut open.cx);
        let (index, action) = open.view.read_with(&open.cx, |view, _| {
            let index = view.sheet.cursor;
            (index, view.sheet.ranked[index].action.clone())
        });
        match key {
            "pagedown" => assert!(index > previous + 1),
            "down" => assert_eq!(index, previous + 1),
            "up" => assert_eq!(index, previous - 1),
            _ => assert_eq!(index, 0),
        }
        let row = bounds(
            &mut open,
            Box::leak(format!("sheet-action-{action}").into_boxed_str()),
        );
        let shown = bounds(&mut open, "sheet-shown");
        assert!(row.top() >= shown.top() && row.bottom() <= shown.bottom());
        previous = index;
    }
    let row = bounds(&mut open, "sheet-wording-1");
    open.cx
        .simulate_mouse_move(row.center(), None, Modifiers::none());
    draw(&mut open.cx);
    open.view.read_with(&open.cx, |view, _| {
        assert_eq!(view.sheet.hover, Some(super::sheet::Hover::Result(1)));
    });
    open.cx.simulate_click(row.center(), Modifiers::none());
    draw(&mut open.cx);
    assert_eq!(
        open.view.read_with(&open.cx, |view, _| view.sheet.cursor),
        1
    );
}

fn assert_other_pane_revealed(open: &mut Open, phase: &str, height: f32) {
    let scroll = open
        .handle
        .update(&mut open.cx, |_, window, cx| {
            let view = open.view.read(cx);
            let sheet = &view.sheet;
            assert!(
                view.results_focus.is_focused(window),
                "{phase}: result focus"
            );
            assert!(sheet.query.is_empty() && sheet.chosen());
            assert!(sheet.bindings.filter == Filter::All);
            let result = &sheet.ranked[sheet.cursor];
            assert_eq!(
                result.label.resolve(&sheet.catalog),
                "Show folder in other pane"
            );
            sheet.scroll
        })
        .unwrap();
    let shown = bounds(open, "sheet-shown");
    let row = open
        .cx
        .debug_bounds("sheet-action-openInOtherPane")
        .unwrap_or_else(|| panic!("{phase}: focused row unmounted at scroll {scroll}px"));
    assert_eq!(row.size.height, px(height), "{phase}: row height");
    assert!(
        row.top() >= shown.top()
            && row.bottom() <= shown.bottom()
            && row.left() >= shown.left()
            && row.right() <= shown.right(),
        "{phase}: focused row {row:?} outside {shown:?} at scroll {scroll}px"
    );
}

fn settle(open: &mut Open) {
    for _ in 0..2 {
        draw(&mut open.cx);
        open.cx
            .update(|window, cx| window.run_next_frame_callbacks(cx));
    }
}

#[test]
fn crowded_shortcuts_reveals_the_focused_row_across_resizes() {
    let mut open = commander(560., 720., 20);
    settle(&mut open);
    for key in ["ctrl-f", "down", "pagedown", "pagedown", "down", "down"] {
        open.cx.simulate_keystrokes(key);
        settle(&mut open);
    }
    assert_other_pane_revealed(&mut open, "before resize", 56.);
    for (width, height, row, phase) in [
        (1280., 800., 28., "after widening"),
        (560., 720., 56., "after narrowing"),
    ] {
        open.cx.simulate_resize(size(px(width), px(height)));
        settle(&mut open);
        assert_other_pane_revealed(&mut open, phase, row);
    }

    let before = open.view.read_with(&open.cx, |view, _| view.sheet.scroll);
    let pointer = bounds(&mut open, "sheet-shown").center();
    notch(&mut open.cx, pointer, -1.);
    settle(&mut open);
    open.view.read_with(&open.cx, |view, _| {
        let sheet = &view.sheet;
        assert_eq!(sheet.ranked[sheet.cursor].action, "openInOtherPane");
        assert_eq!(sheet.scroll, before - super::scroll_tests::NOTCH_PX);
    });
}
