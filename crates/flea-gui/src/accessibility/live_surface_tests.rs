//! Live accessibility tree coverage for status announcements, dialogs, reload and picker grid.
use crate::g2::status_feedback::line::MessageLine;
use crate::g2::status_feedback::state::StateMessage;
use flea::jsondoc::{self, Json};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{div, prelude::*, px, Entity, TestAppContext, Window};
use std::sync::Arc;

struct Host<V: gpui::Render>(Entity<V>);

impl<V: gpui::Render> gpui::Render for Host<V> {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().w(px(640.)).h(px(120.)).child(self.0.clone())
    }
}

fn a11y_nodes(window: &Window) -> Vec<(String, Json)> {
    let raw = window.debug_a11y_tree_json().expect("a11y tree");
    let tree = jsondoc::parse(&raw).expect("valid a11y json");
    tree.get("nodes")
        .and_then(Json::as_object)
        .expect("nodes map")
        .to_vec()
}

fn node_role(node: &Json) -> Option<&str> {
    node.get("aria")
        .and_then(|aria| aria.get("role"))
        .and_then(Json::as_str)
}

fn node_label(node: &Json) -> Option<&str> {
    node.get("aria")
        .and_then(|aria| aria.get("label"))
        .and_then(Json::as_str)
}

#[gpui::test]
fn status_message_line_exposes_live_announcements_and_undo_button(cx: &mut TestAppContext) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let (host, cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| MessageLine::new("default", catalog.clone(), cx)))
    });
    let line = host.read_with(cx, |host, _| host.0.clone());
    cx.simulate_accessibility_activation();

    line.update(cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say("Copied 1 item", false, "", Hint::Undo, now);
        });
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let nodes = a11y_nodes(window);
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Status")
                    && node_label(node).is_some_and(|label| label.contains("Copied 1 item"))
            }),
            "receipt must expose a Status live node"
        );
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Button")
                    && node_label(node).is_some_and(|label| label.to_lowercase().contains("undo"))
            }),
            "undo target must expose a Button node"
        );
    });

    line.update(cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say("Permission denied", true, "", Hint::None, now);
        });
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let nodes = a11y_nodes(window);
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Alert")
                    && node_label(node).is_some_and(|label| label.contains("Permission denied"))
            }),
            "error must expose an Alert live node"
        );
    });
}

#[gpui::test]
fn state_reload_button_exposes_accessible_button_role_and_label(cx: &mut TestAppContext) {
    let (host, cx) = cx.add_window_view(|_, cx| Host(cx.new(|_| StateMessage::new())));
    let state = host.read_with(cx, |host, _| host.0.clone());
    cx.simulate_accessibility_activation();
    state.update(cx, |view, cx| {
        view.set(
            Some(crate::g2::status_feedback::state::Facts {
                kind: crate::g2::status_feedback::state::Kind::Waiting,
                sentence: "Waiting for network".into(),
                detail: String::new().into(),
                reload: Some("Reload".into()),
            }),
            cx,
        );
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let nodes = a11y_nodes(window);
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Button") && node_label(node) == Some("Reload")
            }),
            "fb1-reload must expose a labelled Button node"
        );
    });
}
