//! Regression tests for Command Palette rerank fallback visibility and offscreen Enter guard.
use super::command_palette_tests::shell_with_files;
use crate::{backend::Backend, state::Shell};
use flea::jsondoc::{self, Json};
use gpui::accesskit::{NodeId, Role as AkRole};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};

fn draw_a11y(cx: &mut VisualTestContext) -> Json {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        jsondoc::parse(&window.debug_a11y_tree_json().expect("a11y tree")).unwrap()
    })
}

fn keys(cx: &mut VisualTestContext, seq: &str) {
    cx.simulate_keystrokes(seq);
    cx.run_until_parked();
}

fn deliver_clip(shell: &Entity<Shell>, clip: &str, cx: &mut VisualTestContext) {
    let line = format!(r#"{{"t":"clip","op":"changed","clip":"{clip}","paths":[],"token":""}}"#);
    shell.update_in(cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&line), window, cx);
    });
    cx.run_until_parked();
}

fn selected_list_item(cx: &mut VisualTestContext) -> Option<(Option<NodeId>, NodeId, bool)> {
    cx.update(|window, _| {
        let update = window.last_a11y_update()?;
        let (sel_id, sel_node) = update
            .tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == AkRole::ListItem && n.is_selected() == Some(true))?;
        let list = update
            .tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == AkRole::List && n.children().contains(sel_id))?;
        Some((list.1.active_descendant(), *sel_id, sel_node.is_disabled()))
    })
}

fn navigate_down_to_enabled_paste(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let paste_idx = shell.read_with(cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        sheet
            .ranked
            .iter()
            .position(|r| r.action == "paste" && !r.disabled)
            .expect("enabled Paste row in unfiltered palette")
    });
    for _ in 0..=paste_idx + 2 {
        let at_paste = shell.read_with(cx, |shell, cx| {
            let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
            sheet.ranked[sheet.cursor].action == "paste"
        });
        if at_paste {
            break;
        }
        keys(cx, "down");
        draw_a11y(cx);
    }
    shell.read_with(cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap().read(cx);
        let row = &view.sheet.ranked[view.sheet.cursor];
        assert_eq!(row.action, "paste", "cursor reached Paste");
        assert!(!row.disabled, "Paste is enabled with image clipboard");
        assert!(
            view.sheet.scroll > 64.,
            "first group scrolled offscreen at Paste, got scroll={}",
            view.sheet.scroll
        );
        assert!(
            view.probe.bounds("palette-selected").is_some(),
            "Paste painted as palette-selected"
        );
    });
}

#[gpui::test]
fn command_palette_rerank_fallback_reveals_replacement_and_announces_a11y(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["sample.txt"], cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();

    deliver_clip(&shell, "image", &mut cx);
    keys(&mut cx, "ctrl-shift-p");
    draw_a11y(&mut cx);

    navigate_down_to_enabled_paste(&shell, &mut cx);

    // Clearing the clipboard while the palette is open disables Paste and falls back to row 0.
    deliver_clip(&shell, "none", &mut cx);
    let _tree = draw_a11y(&mut cx);

    shell.read_with(&cx, |shell, cx| {
        let view = shell
            .settings
            .sheet
            .as_ref()
            .expect("palette stays open")
            .read(cx);
        let row = &view.sheet.ranked[view.sheet.cursor];
        assert_ne!(
            row.action, "paste",
            "fallback moved off newly disabled Paste"
        );
        assert!(!row.disabled, "replacement row must be enabled");
        let body = view.probe.bounds("body").expect("palette body bounds");
        let selected = view
            .probe
            .bounds("palette-selected")
            .expect("replacement selection must be scrolled into view and painted");
        assert!(
            selected.top() >= body.top() && selected.bottom() <= body.bottom(),
            "replacement {selected:?} must lie inside body {body:?}"
        );
    });
    let (active, selected, disabled) =
        selected_list_item(&mut cx).expect("replacement ListItem must be exposed in AccessKit");
    assert!(!disabled, "replacement ListItem must not be disabled");
    assert_eq!(
        active,
        Some(selected),
        "List active_descendant must announce visible replacement"
    );
}

#[gpui::test]
fn command_palette_enter_refuses_offscreen_target_regardless_of_scroll_mode(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _) = shell_with_files(&["sample.txt"], cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();

    keys(&mut cx, "ctrl-shift-p");
    draw_a11y(&mut cx);

    // Scroll past row 0 via keyboard navigation only (no wheel event).
    for _ in 0..14 {
        keys(&mut cx, "down");
        draw_a11y(&mut cx);
    }
    shell.update(&mut cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap();
        view.update(cx, |view, _| {
            assert!(view.sheet.scroll > 64., "scrolled past row 0");
            let target = view
                .sheet
                .ranked
                .iter()
                .position(|r| !r.disabled)
                .expect("enabled row 0");
            assert_eq!(target, 0);
            view.sheet.cursor = target;
            view.sheet.moved = false;
        });
    });

    // First Enter on an offscreen target in non-wheel mode must refuse activation and arm reveal.
    cx.simulate_keystrokes("enter");
    shell.read_with(&cx, |shell, cx| {
        let view = shell
            .settings
            .sheet
            .as_ref()
            .expect("Enter must refuse offscreen target even without Wheel scroll")
            .read(cx);
        assert_eq!(
            view.sheet.decided, None,
            "offscreen target must not dispatch on Enter"
        );
    });
    draw_a11y(&mut cx);
    shell.read_with(&cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap().read(cx);
        let body = view.probe.bounds("body").unwrap();
        let selected = view
            .probe
            .bounds("palette-selected")
            .expect("revealed target painted");
        assert!(selected.top() >= body.top() && selected.bottom() <= body.bottom());
    });
    let (active, selected, disabled) =
        selected_list_item(&mut cx).expect("revealed ListItem exposed in AccessKit");
    assert!(!disabled);
    assert_eq!(active, Some(selected));

    // Second Enter once visible and painted activates cleanly.
    keys(&mut cx, "enter");
    shell.read_with(&cx, |shell, _| {
        assert!(
            shell.settings.sheet.is_none(),
            "second Enter after reveal activates visible target"
        );
    });
}
