//! Regression tests for Command Palette, Keyboard Shortcuts, Tag Names, and Preview Eligibility accessibility and copy.
use super::command_palette_tests::shell_with_files;
use super::{
    panel::Side,
    seams::{Facts, MemoryStore},
    view::SettingsView,
};
use flea::jsondoc::{self, Json};
use flea::ui_logic_settings_pages::palette::Eligibility;
use gpui::accesskit::{Action, ActionRequest, NodeId, Role as AkRole, TreeId};
use gpui::{px, size, TestAppContext, VisualTestContext};

fn a11y_tree(cx: &mut VisualTestContext) -> Json {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        jsondoc::parse(&window.debug_a11y_tree_json().expect("a11y tree")).unwrap()
    })
}

fn find_nodes<'a>(tree: &'a Json, role: &str) -> Vec<(&'a str, &'a Json)> {
    tree.get("nodes")
        .and_then(Json::as_object)
        .unwrap()
        .iter()
        .filter_map(|(id, node)| {
            let aria = node.get("aria")?;
            (aria.get("role").and_then(Json::as_str) == Some(role)).then_some((id.as_str(), aria))
        })
        .collect()
}

fn node_labels<'a>(tree: &'a Json, role: &str) -> Vec<&'a str> {
    find_nodes(tree, role)
        .into_iter()
        .filter_map(|(_, aria)| aria.get("label").and_then(Json::as_str))
        .collect()
}

fn has_click(aria: &Json) -> bool {
    aria.get("on_action")
        .and_then(Json::as_array)
        .is_some_and(|acts| acts.iter().any(|a| a.as_str() == Some("Click")))
}

fn selected_item(tree: &Json) -> (&str, &Json) {
    find_nodes(tree, "ListItem")
        .into_iter()
        .find(|(_, aria)| aria.get("selected").and_then(Json::as_bool) == Some(true))
        .expect("selected ListItem in tree")
}

fn str_field<'a>(obj: &'a Json, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Json::as_str)
}

fn keys(cx: &mut VisualTestContext, seq: &str) {
    cx.simulate_keystrokes(seq);
    cx.run_until_parked();
}

fn palette_list_active_and_selected(cx: &mut VisualTestContext) -> (Option<NodeId>, NodeId) {
    cx.update(|window, _| {
        let update = window.last_a11y_update().expect("a11y update");
        let selected = update
            .tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == AkRole::ListItem && n.is_selected() == Some(true))
            .expect("selected ListItem NodeId");
        let list = update
            .tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == AkRole::List && node.children().contains(&selected.0))
            .expect("palette-results List node owning selected ListItem");
        (list.1.active_descendant(), selected.0)
    })
}

fn find_list_item_node(cx: &mut VisualTestContext, label: &str) -> (NodeId, bool, bool) {
    cx.update(|window, _| {
        let update = window.last_a11y_update().expect("a11y update");
        let (id, node) = update
            .tree
            .nodes
            .iter()
            .find(|(_, n)| n.role() == AkRole::ListItem && n.label() == Some(label))
            .unwrap_or_else(|| panic!("ListItem {label:?} not found"));
        (*id, node.is_disabled(), node.supports_action(Action::Click))
    })
}

fn dispatch_a11y_click(cx: &mut VisualTestContext, target_node: NodeId) {
    cx.update(|window, cx| {
        window.perform_a11y_action(
            ActionRequest {
                action: Action::Click,
                target_tree: TreeId::ROOT,
                target_node,
                data: None,
            },
            cx,
        );
    });
    cx.run_until_parked();
}

#[gpui::test]
fn command_palette_a11y_exposes_input_rows_shortcuts_selection_and_disabled(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _sent) = shell_with_files(&["sample.txt"], cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();

    keys(&mut cx, "ctrl-shift-p");
    let tree0 = a11y_tree(&mut cx);
    let inputs = find_nodes(&tree0, "TextInput");
    assert_eq!(inputs.len(), 1, "palette exposes one editable TextInput");
    let (input_id, input_aria) = inputs[0];
    assert_eq!(str_field(input_aria, "label"), Some("Type a command"));
    assert_eq!(str_field(&tree0, "active_descendant_focus"), Some(input_id));

    let (selected0_id, selected0_aria) = selected_item(&tree0);
    let selected0_label = str_field(selected0_aria, "label").unwrap().to_owned();
    let selected0_id = selected0_id.to_owned();
    let (active0, selected0_node) = palette_list_active_and_selected(&mut cx);
    assert_eq!(active0, Some(selected0_node));

    keys(&mut cx, "down down");
    let tree1 = a11y_tree(&mut cx);
    let (selected1_id, selected1_aria) = selected_item(&tree1);
    assert_ne!(selected1_id, selected0_id, "Down moves selected ListItem");
    let (active1, selected1_node) = palette_list_active_and_selected(&mut cx);
    assert_ne!(selected1_node, selected0_node);
    assert_eq!(active1, Some(selected1_node));
    let label1 = str_field(selected1_aria, "label").unwrap();
    assert_ne!(label1, selected0_label);
    assert!(
        node_labels(&tree1, "Status")
            .iter()
            .any(|text| text.contains(label1)),
        "live status announces moved command {label1:?}"
    );

    keys(&mut cx, "r e n a m e");
    let tree2 = a11y_tree(&mut cx);
    let (_, rename) = find_nodes(&tree2, "ListItem")
        .into_iter()
        .find(|(_, aria)| str_field(aria, "label") == Some("Rename"))
        .expect("filtered Rename row exposed");
    assert!(str_field(rename, "keyboard_shortcut").is_some_and(|k| !k.is_empty()));
    assert!(str_field(rename, "description").is_some_and(|d| !d.is_empty()));
    assert!(has_click(rename), "enabled Rename supports Click");
    assert_eq!(node_labels(&tree2, "TextInput"), vec!["Type a command"]);

    keys(&mut cx, "escape");
    keys(&mut cx, "ctrl-shift-p");
    keys(&mut cx, "t r a s h");
    let tree3 = a11y_tree(&mut cx);
    assert!(
        node_labels(&tree3, "ListItem")
            .iter()
            .any(|name| name.to_ascii_lowercase().contains("trash")),
        "trash query exposes matching palette rows"
    );

    // Dispatch AccessKit Click on an enabled result row and verify end-to-end activation.
    keys(&mut cx, "escape");
    keys(&mut cx, "ctrl-shift-p");
    keys(&mut cx, "g r i d");
    let _tree_grid = a11y_tree(&mut cx);
    let (grid_node, grid_disabled, grid_clickable) = find_list_item_node(&mut cx, "Grid view");
    assert!(!grid_disabled && grid_clickable);
    let (grid_active, grid_selected) = palette_list_active_and_selected(&mut cx);
    assert_eq!(grid_selected, grid_node);
    assert_eq!(grid_active, Some(grid_node));
    dispatch_a11y_click(&mut cx, grid_node);
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none(), "AT Click closes palette");
        assert_eq!(shell.view, crate::window::startup::View::Grid);
    });

    let (empty_shell, mut ecx, _esent) = shell_with_files(&[], &mut cx);
    ecx.simulate_resize(size(px(1280.), px(800.)));
    ecx.simulate_accessibility_activation();
    keys(&mut ecx, "ctrl-shift-p");
    // In an empty folder, row 0 is disabled ("No items"); initial focus must land on an enabled row.
    let empty_open_tree = a11y_tree(&mut ecx);
    let (_, initial_sel) = selected_item(&empty_open_tree);
    assert!(
        has_click(initial_sel),
        "empty-folder palette initial cursor must be enabled, got {initial_sel:?}"
    );
    let (empty_active, empty_sel_node) = palette_list_active_and_selected(&mut ecx);
    assert_eq!(empty_active, Some(empty_sel_node));
    empty_shell.read_with(&ecx, |s, cx| {
        let sheet = &s.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert!(
            sheet.ranked[0].disabled,
            "row 0 is disabled in empty folder"
        );
        assert!(!sheet.ranked[sheet.cursor].disabled, "cursor is enabled");
    });
    keys(&mut ecx, "r e n a m e");
    let empty_tree = a11y_tree(&mut ecx);
    let (_, disabled_rename) = find_nodes(&empty_tree, "ListItem")
        .into_iter()
        .find(|(_, aria)| aria.get("label").and_then(Json::as_str) == Some("Rename"))
        .expect("disabled Rename exposed in tree");
    assert!(!has_click(disabled_rename), "disabled row omits Click");
    assert!(disabled_rename
        .get("description")
        .and_then(Json::as_str)
        .is_some_and(|desc| desc.contains("No items")));
    let (disabled_id, is_disabled, supports_click) = find_list_item_node(&mut ecx, "Rename");
    assert!(is_disabled && !supports_click);
    dispatch_a11y_click(&mut ecx, disabled_id);
    assert!(
        empty_shell.read_with(&ecx, |s, _| s.settings.sheet.is_some()),
        "AT Click on disabled row does not activate or close palette"
    );
}

#[gpui::test]
fn shortcuts_sheet_edit_buttons_name_action_and_keys(cx: &mut TestAppContext) {
    let (shell, mut cx, _sent) = shell_with_files(&["sample.txt"], cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.user_keys.sample_keys = Some(crate::window::user_keys::test_fixture::samples);
        crate::window::user_keys::test_fixture::seed(shell, cx);
        shell.open_sheet(window, cx);
    });
    cx.run_until_parked();
    let tree = a11y_tree(&mut cx);
    let labels = node_labels(&tree, "Button");
    assert!(!labels.contains(&"Change"), "no bare Change: {labels:?}");
    let change_buttons: Vec<&str> = labels
        .into_iter()
        .filter(|label| label.starts_with("Change: "))
        .collect();
    assert!(change_buttons.len() >= 5, "got {change_buttons:?}");
    assert!(change_buttons
        .iter()
        .all(|label| label.contains(", ") && !label.contains("keys.action.")));
    let unique: std::collections::HashSet<&str> = change_buttons.iter().copied().collect();
    assert_eq!(unique.len(), change_buttons.len());
}

#[gpui::test]
fn settings_tag_name_exposes_saved_alias_and_named_reset(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(crate::palette::Theme::default()));
    let (view, mut cx) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let mut panel = super::panel::Panel::new(
            Box::new(MemoryStore::new(Json::Null)),
            Facts::default(),
            super::tests::english(),
        );
        panel.show_section("places");
        panel.cursor = panel
            .rows
            .iter()
            .position(|row| row.id == "tagNames.red")
            .expect("Red tag row");
        panel.side = Side::Pane;
        let view = SettingsView::new(panel, cx);
        window.focus(&view.focus, cx);
        view
    });
    cx.simulate_resize(size(px(1280.), px(800.)));
    cx.simulate_accessibility_activation();

    keys(&mut cx, "enter");
    keys(&mut cx, "U r g e n t");
    keys(&mut cx, "enter");

    let saved = a11y_tree(&mut cx);
    let buttons = node_labels(&saved, "Button");
    assert!(buttons.contains(&"Red (Urgent)"), "{buttons:?}");
    assert!(buttons.contains(&"Reset name (Red)"), "{buttons:?}");

    view.update(&mut cx, |view, cx| {
        view.panel.reset_tag_name(0);
        view.flush(cx);
    });
    cx.run_until_parked();
    let reset = a11y_tree(&mut cx);
    let reset_buttons = node_labels(&reset, "Button");
    assert!(reset_buttons.contains(&"Red"), "{reset_buttons:?}");
    assert!(!reset_buttons
        .iter()
        .any(|b| b.contains("Urgent") || b.contains("Reset name") || b.contains("Reset Name")));
}

#[test]
fn palette_eligibility_distinguishes_hidden_text_and_pdf_previews() {
    let hidden = Eligibility::new(Eligibility::HAS_ROWS);
    assert_eq!(
        hidden.unavailable_reason("focusPreview"),
        Some("palette.reason.preview_only")
    );
    for pdf_action in ["zoomIn", "zoomOut", "expand"] {
        assert_eq!(
            hidden.unavailable_reason(pdf_action),
            Some("palette.reason.preview_only")
        );
    }

    let text_open = Eligibility::new(Eligibility::HAS_ROWS | Eligibility::HAS_PREVIEW);
    assert_eq!(text_open.unavailable_reason("focusPreview"), None);
    for pdf_action in ["zoomIn", "zoomOut", "expand"] {
        assert_eq!(
            text_open.unavailable_reason(pdf_action),
            Some("palette.reason.pdf_only")
        );
    }

    let pdf_open =
        Eligibility::new(Eligibility::HAS_ROWS | Eligibility::HAS_PREVIEW | Eligibility::HAS_PDF);
    assert_eq!(pdf_open.unavailable_reason("focusPreview"), None);
    for pdf_action in ["zoomIn", "zoomOut", "expand"] {
        assert_eq!(pdf_open.unavailable_reason(pdf_action), None);
    }
}

#[gpui::test]
fn palette_filters_hidden_retained_preview_and_reports_pdf_only_for_text(cx: &mut TestAppContext) {
    let (shell, mut cx, _sent) = shell_with_files(&["sample.txt"], cx);
    cx.simulate_resize(size(px(1280.), px(800.)));
    keys(&mut cx, "ctrl-1");

    // Open text preview pane (Alt+P in default preset).
    keys(&mut cx, "alt-p");
    shell.read_with(&cx, |shell, cx| {
        let preview = shell.panes[0].as_ref().unwrap().preview.as_ref().unwrap();
        assert!(preview.read(cx).visible, "preview pane is visible");
    });

    // With text preview open: focusPreview enabled; zoomIn/zoomOut/expand say "PDF preview only".
    keys(&mut cx, "ctrl-shift-p");
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let find = |action: &str| {
            sheet
                .ranked
                .iter()
                .find(|r| r.action == action)
                .unwrap_or_else(|| panic!("missing {action}"))
        };
        let focus = find("focusPreview");
        assert!(
            !focus.disabled,
            "focusPreview should be enabled; elig={:?}, reason={:?}",
            sheet.eligibility,
            focus.reason.resolve(&sheet.catalog)
        );
        for action in ["zoomIn", "zoomOut", "expand"] {
            let row = find(action);
            assert!(row.disabled, "{action} disabled on text preview");
            assert_eq!(
                row.reason.resolve(&sheet.catalog),
                "PDF preview only",
                "{action} reports PDF-only reason"
            );
        }
    });

    // Close palette, hide preview (Alt+P retains preview entity with visible=false), reopen palette.
    keys(&mut cx, "escape");
    keys(&mut cx, "alt-p");
    shell.read_with(&cx, |shell, cx| {
        let preview = shell.panes[0].as_ref().unwrap().preview.as_ref().unwrap();
        assert!(!preview.read(cx).visible, "preview entity retained hidden");
    });
    keys(&mut cx, "ctrl-shift-p");
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        let find = |action: &str| {
            sheet
                .ranked
                .iter()
                .find(|r| r.action == action)
                .unwrap_or_else(|| panic!("missing {action}"))
        };
        let focus = find("focusPreview");
        assert!(focus.disabled, "focusPreview disabled when preview hidden");
        assert_eq!(focus.reason.resolve(&sheet.catalog), "Preview not open");
        for action in ["zoomIn", "zoomOut", "expand"] {
            let row = find(action);
            assert!(row.disabled);
            assert_eq!(row.reason.resolve(&sheet.catalog), "Preview not open");
        }
    });
}
