use super::*;
use flea::jsondoc::{self, Json};
use gpui::VisualTestContext;

#[test]
fn accessibility_run_and_selection_use_unicode_scalars_and_preserve_direction() {
    let mut entry = Entry::default();
    entry.begin("é🦀 猫");
    let node = run(entry.text.clone());
    assert_eq!(node.value(), Some("é🦀 猫"));
    assert_eq!(node.character_lengths(), &[2, 4, 1, 3]);
    assert_eq!(node.word_starts(), &[0, 3]);
    let at = |index| TextPosition {
        node: NodeId(42),
        character_index: index,
    };
    let range = TextSelection {
        anchor: at(4),
        focus: at(1),
    };
    let mut request = Request {
        generation: entry.generation,
        revision: entry.revision,
        selection: Some(range),
    };
    assert!(request.apply(&mut entry));
    assert_eq!(entry.selected, 2..10);
    assert!(entry.reversed);
    assert_eq!(selection(&entry, NodeId(42)), range);
    assert!(!request.apply(&mut entry), "obsolete revision");
    request.revision = entry.revision;
    request.selection = Some(TextSelection {
        anchor: at(1),
        focus: at(5),
    });
    assert!(!request.apply(&mut entry), "past the end");
    request.selection = Some(TextSelection {
        anchor: at(0),
        focus: at(0),
    });
    assert!(request.apply(&mut entry));
    assert_eq!(entry.selected, 0..0);
}

#[test]
fn accessibility_rejects_private_composing_or_replaced_sessions() {
    let mut entry = Entry::default();
    entry.begin("");
    assert!(run(String::new()).character_lengths().is_empty());
    let mut request = Request {
        generation: entry.generation,
        revision: entry.revision,
        selection: None,
    };
    entry.kind = Kind::Private;
    assert!(!request.apply(&mut entry));
    entry.kind = Kind::Text;
    entry.marked = Some(0..0);
    assert!(!request.apply(&mut entry));
    entry.begin("another");
    request.revision = entry.revision;
    assert!(!request.apply(&mut entry));
    entry.close();
    assert!(!request.apply(&mut entry));
}

/// Examine the actual GPUI tree delivered to AccessKit, including focus.
pub(crate) fn focused_entry(cx: &mut VisualTestContext, expected: Option<&str>) {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let source = window.debug_a11y_tree_json().unwrap();
        let tree = jsondoc::parse(&source).unwrap();
        let nodes = tree.get("nodes").unwrap();
        let focused = tree
            .get("active_descendant_focus")
            .and_then(Json::as_str)
            .or_else(|| tree.get("gpui_focus").and_then(Json::as_str))
            .expect("focused editor");
        let field = nodes.get(focused).unwrap();
        let aria = field.get("aria").unwrap();
        let role = aria.get("role").and_then(Json::as_str);
        let actions = aria
            .get("on_action")
            .and_then(Json::as_array)
            .unwrap_or_default();
        let supports = |name| actions.iter().any(|a| a.as_str() == Some(name));
        if let Some(text) = expected {
            assert_eq!(role, Some("TextInput"), "{field:?}");
            assert!(
                supports("SetTextSelection")
                    && supports("ReplaceSelectedText")
                    && supports("SetValue")
            );
            let children = field.get("children").and_then(Json::as_array).unwrap();
            let value = children.iter().find_map(|id| {
                let aria = nodes.get(id.as_str()?)?.get("aria")?;
                (aria.get("role")?.as_str()? == "TextRun").then(|| aria.get("value")?.as_str())?
            });
            assert_eq!(value, Some(text));
        } else {
            assert_eq!(role, Some("PasswordInput"), "{field:?}");
            assert!(aria.get("value").is_none() && field.get("children").is_none());
            assert!(
                !supports("SetTextSelection")
                    && !supports("ReplaceSelectedText")
                    && !supports("SetValue")
            );
            assert!(!source.contains("private-sentinel"));
        }
    });
}

/// The shared operation fixture starts with 320 anonymous rows. Give them
/// real, distinct file names before the first frame, as a directory has.
pub(crate) fn name_listing(shell: &mut crate::state::Shell) {
    let host = shell.panes[0].as_mut().unwrap();
    let listing = Rc::get_mut(&mut host.pane.held).unwrap();
    for (index, row) in listing.rows.iter_mut().enumerate() {
        row.name = format!("fixture-{index}.txt");
    }
}
