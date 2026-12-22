use super::*;
use flea::jsondoc::{self, Json};
use gpui::VisualTestContext;
use std::cell::RefCell;

thread_local! {
    static LISTENERS: RefCell<Vec<(Spans, Listener)>> = const { RefCell::new(Vec::new()) };
}

/// Keep what `bind` registered, since GPUI's own action queue is private to it.
pub(super) fn listen(spans: &Spans, respond: &Listener) {
    LISTENERS.with_borrow_mut(|all| all.push((spans.clone(), respond.clone())));
}

/// How many editors this test has bound so far.
pub(crate) fn bound() -> usize {
    LISTENERS.with_borrow(Vec::len)
}

#[test]
fn accessibility_run_and_selection_use_unicode_scalars_and_preserve_direction() {
    let mut entry = Entry::default();
    entry.begin("é🦀 猫");
    let line = runs(&entry.text, |_| NodeId(42));
    let [(span, node)] = line.as_slice() else {
        panic!("a short line is one run");
    };
    assert_eq!(node.value(), Some("é🦀 猫"));
    assert_eq!(node.character_lengths(), &[2, 4, 1, 3]);
    assert_eq!(node.word_starts(), &[0, 3]);
    assert_eq!((node.previous_on_line(), node.next_on_line()), (None, None));
    assert_eq!((span.start, span.len), (0, 4));
    let mut request = Request {
        generation: entry.generation,
        revision: entry.revision,
        selection: Some((4, 1)),
    };
    assert!(request.apply(&mut entry));
    assert_eq!(entry.selected, 2..10);
    assert!(entry.reversed);
    assert_eq!(selection(&entry), (4, 1));
    assert!(!request.apply(&mut entry), "obsolete revision");
    request.revision = entry.revision;
    request.selection = Some((1, 5));
    assert!(!request.apply(&mut entry), "past the end");
    assert_eq!(entry.selected, 2..10, "neither endpoint moved");
    request.selection = Some((0, 0));
    assert!(request.apply(&mut entry));
    assert_eq!(entry.selected, 0..0);
}

#[test]
fn accessibility_rejects_private_composing_or_replaced_sessions() {
    let mut entry = Entry::default();
    entry.begin("");
    let empty = runs("", |_| NodeId(42));
    assert!(empty.len() == 1 && empty[0].1.character_lengths().is_empty());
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

/// The tree of a fresh frame, as GPUI delivers it to AccessKit.
fn drawn_tree(window: &mut Window, cx: &mut App) -> (String, Json) {
    window.refresh();
    window.draw(cx).clear(cx);
    let source = window.debug_a11y_tree_json().unwrap();
    let tree = jsondoc::parse(&source).unwrap();
    (source, tree)
}

fn focused_field(tree: &Json) -> &Json {
    let focused = tree
        .get("active_descendant_focus")
        .and_then(Json::as_str)
        .or_else(|| tree.get("gpui_focus").and_then(Json::as_str))
        .expect("focused editor");
    tree.get("nodes").unwrap().get(focused).unwrap()
}

fn node_id(node: &Json) -> NodeId {
    let id = node.get("accesskit_id").and_then(Json::as_str).unwrap();
    NodeId(id.parse().unwrap())
}

/// The field's text runs in order: each one's id and value.
fn text_runs(tree: &Json, field: &Json) -> Vec<(NodeId, String)> {
    let children = field.get("children").and_then(Json::as_array);
    children
        .unwrap_or_default()
        .iter()
        .filter_map(|id| {
            let node = tree.get("nodes")?.get(id.as_str()?)?;
            let aria = node.get("aria")?;
            (aria.get("role")?.as_str()? == "TextRun")
                .then(|| Some((node_id(node), aria.get("value")?.as_str()?.to_owned())))?
        })
        .collect()
}

/// The focused editor's own id, as an assistive client holds it for a later request.
pub(crate) fn editor_id(cx: &mut VisualTestContext) -> NodeId {
    cx.update(|window, cx| node_id(focused_field(&drawn_tree(window, cx).1)))
}

/// Route a request as GPUI does: to the listeners the latest frame registered
/// under its target, or to nobody once that id has left the tree.
pub(crate) fn dispatch(
    cx: &mut VisualTestContext,
    target: NodeId,
    action: Action,
    data: ActionData,
) -> bool {
    cx.update(|window, cx| {
        let (_, tree) = drawn_tree(window, cx);
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        let Some((_, field)) = nodes.iter().find(|(_, node)| node_id(node) == target) else {
            return false;
        };
        let run = text_runs(&tree, field)[0].0;
        let respond = LISTENERS.with_borrow(|all| {
            let live = |spans: &Spans| spans.get().is_some_and(|line| line[0].node == run);
            let found = all.iter().rfind(|(spans, _)| live(spans));
            found.map(|(_, respond)| respond.clone())
        });
        respond.expect("a bound editor")(action, Some(&data), window, cx);
        true
    })
}

/// Select in the focused editor by whole-line character indices.
pub(crate) fn select(cx: &mut VisualTestContext, anchor: usize, focus: usize) {
    let (target, range) = cx.update(|window, cx| {
        let (_, tree) = drawn_tree(window, cx);
        let field = focused_field(&tree);
        let runs = text_runs(&tree, field);
        let at = |mut index: usize| {
            for (node, value) in &runs {
                let len = value.chars().count();
                if index <= len {
                    return TextPosition {
                        node: *node,
                        character_index: index,
                    };
                }
                index -= len;
            }
            panic!("past the end of the line");
        };
        let range = TextSelection {
            anchor: at(anchor),
            focus: at(focus),
        };
        (node_id(field), range)
    });
    let data = ActionData::SetTextSelection(range);
    assert!(dispatch(cx, target, Action::SetTextSelection, data));
}

/// String edits queued for `stale` must miss the editor that took its place.
pub(crate) fn assert_replaced(cx: &mut VisualTestContext, stale: NodeId, expected: &str) {
    let live = editor_id(cx);
    assert_ne!(live, stale, "a new session is a new node");
    for action in [Action::SetValue, Action::ReplaceSelectedText] {
        let data = ActionData::Value("stale".into());
        assert!(!dispatch(cx, stale, action, data), "{action:?}");
        focused_entry(cx, Some(expected));
    }
    // The same request reaches the session it names.
    let data = ActionData::Value("fresh".into());
    assert!(dispatch(cx, live, Action::SetValue, data));
    focused_entry(cx, Some("fresh"));
}

/// Examine the actual GPUI tree delivered to AccessKit, including focus.
pub(crate) fn focused_entry(cx: &mut VisualTestContext, expected: Option<&str>) {
    cx.update(|window, cx| {
        let (source, tree) = drawn_tree(window, cx);
        let field = focused_field(&tree);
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
            let runs = text_runs(&tree, field);
            assert!(!runs.is_empty(), "{field:?}");
            let value: String = runs.into_iter().map(|(_, value)| value).collect();
            assert_eq!(value, text);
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
