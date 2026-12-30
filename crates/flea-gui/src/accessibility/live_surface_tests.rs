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
    let (host, mut cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| MessageLine::new("default", catalog.clone(), cx)))
    });
    let line = host.read_with(&cx, |host, _| host.0.clone());
    cx.simulate_accessibility_activation();

    line.update(&mut cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say("Copied 1 item", false, "", Hint::Undo, now);
        });
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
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

    line.update(&mut cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say(
                "Permission denied.",
                true,
                "Restored 3 of 6 items. Undo can be tried again.",
                Hint::None,
                now,
            );
        });
    });
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let nodes = a11y_nodes(window);
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Alert")
                    && node_label(node).is_some_and(|label| {
                        label.starts_with(
                            "Permission denied. Restored 3 of 6 items. Undo can be tried again.",
                        )
                    })
            }),
            "the Alert must announce both the cause and the retry detail"
        );
    });
}

#[gpui::test]
fn state_reload_button_exposes_accessible_button_role_and_label(cx: &mut TestAppContext) {
    let (host, mut cx) = cx.add_window_view(|_, cx| Host(cx.new(|_| StateMessage::new())));
    let state = host.read_with(&cx, |host, _| host.0.clone());
    cx.simulate_accessibility_activation();
    state.update(&mut cx, |view, cx| {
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
        window.draw(cx);
        let nodes = a11y_nodes(window);
        assert!(
            nodes.iter().any(|(_, node)| {
                node_role(node) == Some("Button") && node_label(node) == Some("Reload")
            }),
            "fb1-reload must expose a labelled Button node"
        );
    });
}

#[gpui::test]
fn status_live_region_stays_silent_for_searching_and_activity_progress_until_settled(
    cx: &mut TestAppContext,
) {
    let catalog = Arc::new(crate::test_catalogs::english());
    let (host, mut cx) = cx.add_window_view(|_, cx| {
        Host(cx.new(|cx| MessageLine::new("default", catalog.clone(), cx)))
    });
    let line = host.read_with(&cx, |host, _| host.0.clone());
    cx.simulate_accessibility_activation();

    let live_label = |window: &mut Window, cx: &mut gpui::App| -> Option<(String, String)> {
        window.refresh();
        window.draw(cx);
        a11y_nodes(window).into_iter().find_map(|(_, node)| {
            let role = node_role(&node)?;
            matches!(role, "Status" | "Alert")
                .then(|| Some((role.to_owned(), node_label(&node)?.to_owned())))?
        })
    };

    for progress in [
        "1 found · Searching, 12 scanned",
        "4 found · Searching, 88 scanned",
        "9 found · Searching, 240 scanned",
    ] {
        line.update(&mut cx, |line, cx| {
            line.update(cx, |messages, now| {
                messages.set_search_status(progress, true, now);
                messages.set_activity(1, "Copying 1/10", 1, true, false, now);
                messages.set_activity(2, "Moving 2/20", 2, true, false, now);
            });
        });
        cx.update(|window, cx| {
            assert_eq!(
                live_label(window, cx),
                None,
                "live searching and running activity progress must not chatter: {progress}"
            );
        });
    }

    line.update(&mut cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.set_search_status("9 found in 0.6 s", false, now);
        });
    });
    cx.update(|window, cx| {
        assert_eq!(
            live_label(window, cx),
            Some(("Status".into(), "9 found in 0.6 s".into())),
            "landed search result must announce once"
        );
    });

    line.update(&mut cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say("Permission denied", true, "", Hint::None, now);
        });
    });
    let before = cx.update(live_label).expect("standing alert");
    assert_eq!(before.0, "Alert");
    line.update(&mut cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.set_activity(2, "Moving 15/20", 2, true, false, now);
        });
    });
    let after = cx.update(live_label).expect("standing alert unchanged");
    assert_eq!(
        after, before,
        "background activity progress in extra must not repeat a standing Alert"
    );
}
