use super::{
    keys,
    tests::{open, window_shell, Fixture},
    Phase,
};
use crate::{
    g2::file_ops::{geometry::Metrics, palette::CardPalette},
    list::Palette,
    palette::Theme,
};
use gpui::{
    accesskit::{Action, Node},
    Element, Role, TestAppContext, VisualTestContext,
};
use std::fs;

fn seeded_folder(root: &Fixture, name: &str, icon: &str) -> String {
    let folder = root.0.join(name);
    fs::create_dir(&folder).unwrap();
    fs::write(
        folder.join(".directory"),
        format!("[Desktop Entry]\nIcon={icon}\n"),
    )
    .unwrap();
    folder.to_str().unwrap().to_owned()
}

#[gpui::test]
fn change_icon_exposes_dialog_and_focused_text_input_to_accesskit(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let path = seeded_folder(&fixture, "studio", "folder-music");
    let config = fixture.0.join("config");
    let (shell, cx) = window_shell(cx);
    open(cx, &shell, &path, &config);
    let card = shell.read_with(cx, |shell, _| shell.change_icon.clone().unwrap());
    let assert_focused_input = |cx: &mut VisualTestContext, expected: &str| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            card.update(cx, |card, cx| {
                assert!(card.focus.input.is_focused(window));
                let title = card.catalog.tr("dialogs.change_icon.title");
                let input_label = card.catalog.tr("dialogs.change_icon.input");
                let dialog = card.card_shell(title.clone());
                assert!(dialog.id().is_some());
                let mut dialog_node = Node::new(dialog.a11y_role().expect("dialog role"));
                dialog.write_a11y_info(&mut dialog_node);
                assert_eq!(dialog_node.role(), Role::Dialog);
                assert_eq!(dialog_node.label(), Some(title.as_str()));
                let palette = CardPalette::from_list(
                    &Palette::inherited(&window.text_style(), Theme::default()),
                    card.corner,
                );
                let m = Metrics::new(&card.typeface);
                let field = card.input_field(
                    input_label.clone(),
                    palette,
                    &m,
                    card.editable(),
                    window,
                    cx,
                );
                assert!(field.id().is_some());
                let mut node = Node::new(field.a11y_role().expect("text input role"));
                field.write_a11y_info(&mut node);
                assert_eq!(node.role(), Role::TextInput);
                assert_eq!(node.label(), Some(input_label.as_str()));
                assert_eq!(node.value(), Some(expected));
                assert!(node.supports_action(Action::Focus));
            });
        });
    };
    assert_focused_input(cx, "folder-music");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert!(!cx.update(|window, cx| card.read(cx).focus.input.is_focused(window)));
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    assert_focused_input(cx, "folder-music");
    let star_center = cx
        .debug_bounds("change-icon-preset-6")
        .expect("star preset drawn")
        .center();
    cx.simulate_mouse_down(
        star_center,
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.simulate_mouse_up(
        star_center,
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    cx.run_until_parked();
    assert_focused_input(cx, "star");
}

#[gpui::test]
fn change_icon_short_window_size_20_keeps_input_and_apply_reachable(cx: &mut TestAppContext) {
    let fixture = Fixture::new();
    let path = seeded_folder(&fixture, "compact", "folder-music");
    let config = fixture.0.join("config");
    let (shell, cx) = window_shell(cx);
    cx.simulate_resize(gpui::size(gpui::px(480.), gpui::px(320.)));
    open(cx, &shell, &path, &config);
    let card = shell.read_with(cx, |shell, _| shell.change_icon.clone().unwrap());
    card.update(cx, |card, cx| {
        card.typeface = card.typeface.clone().at_base(20);
        cx.notify();
    });
    let redraw = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            for _ in 0..2 {
                window.refresh();
                window.draw(cx).clear(cx);
            }
        });
    };
    let in_view = |bounds: gpui::Bounds<gpui::Pixels>, clip: gpui::Bounds<gpui::Pixels>| {
        bounds.top() >= clip.top()
            && bounds.bottom() <= clip.bottom()
            && bounds.bottom() <= gpui::px(320.)
            && bounds.right() <= gpui::px(480.)
    };
    redraw(cx);
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let input = cx.debug_bounds("change-icon-input").expect("input drawn");
    assert!(in_view(input, body), "input {input:?} outside {body:?}");
    cx.simulate_keystrokes("shift-tab");
    redraw(cx);
    let apply_focused =
        cx.update(|window, cx| card.read(cx).focus.at(keys::Stop::Apply).is_focused(window));
    assert!(apply_focused, "Shift+Tab should focus Apply");
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let apply = cx.debug_bounds("change-icon-apply").expect("apply drawn");
    assert!(in_view(apply, body), "apply {apply:?} outside {body:?}");
    card.update(cx, |card, cx| {
        card.phase = Phase::Failed;
        card.error = "permission denied".into();
        card.body_scroll.scroll_to_bottom();
        cx.notify();
    });
    redraw(cx);
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let apply = cx.debug_bounds("change-icon-apply").expect("apply drawn");
    assert!(
        in_view(apply, body),
        "error apply {apply:?} outside {body:?}"
    );
    cx.simulate_keystrokes("tab");
    redraw(cx);
    let input_focused = cx.update(|window, cx| card.read(cx).focus.input.is_focused(window));
    assert!(input_focused, "Tab from Apply should focus input");
    let body = cx.debug_bounds("change-icon-body").expect("body drawn");
    let input = cx.debug_bounds("change-icon-input").expect("input drawn");
    assert!(
        in_view(input, body),
        "returned input {input:?} outside {body:?}"
    );
}
