//! The dropdown's accessible trigger and the shared card's validated Click handlers.
use super::choice_tests::{draw, drawn, PRESET};
use super::dropdown_tests::{focused, keys, saved, sent, state};
use gpui::{Modifiers, TestAppContext, VisualTestContext};

fn accessible_node(cx: &mut VisualTestContext, label: &str, role: &str, click: bool, active: bool) {
    use flea::jsondoc::{self, Json};

    cx.update(|window, _| {
        let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        let (id, aria) = nodes
            .iter()
            .find_map(|(id, node)| {
                let aria = node.get("aria")?;
                (aria.get("label")?.as_str()? == label).then_some((id, aria))
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        assert_eq!(aria.get("role").and_then(Json::as_str), Some(role));
        let actions = aria
            .get("on_action")
            .and_then(Json::as_array)
            .unwrap_or_default();
        assert_eq!(
            actions
                .iter()
                .any(|action| action.as_str() == Some("Click")),
            click
        );
        let descendant = tree.get("active_descendant_focus").and_then(Json::as_str);
        assert_eq!(descendant == Some(id.as_str()), active);
    });
}

#[gpui::test]
fn icon_set_has_an_accessible_trigger_and_validated_menu_clicks(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = focused(cx, saved("auto"), 1400.);
    let before = sent(&wire);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_accessibility_activation();
    draw(&mut cx);
    accessible_node(&mut cx, "Icon set: Automatic", "Button", true, true);

    // GPUI dispatches button Click as a press and release at its bounds' center.
    let row = drawn(&pane, &mut cx, &format!("row:{PRESET}")).unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    draw(&mut cx);
    assert!(state(&pane, &mut cx).is_some());
    accessible_node(&mut cx, "Breeze", "MenuItem", true, false);

    let target = |index, cx: &mut VisualTestContext| {
        pane.update(cx, |pane, cx| {
            pane.accessible_menu(cx).test_accessible_click(index)
        })
    };
    let unchanged = target(0, &mut cx);
    let stale = target(4, &mut cx);
    cx.update(unchanged);
    assert!(state(&pane, &mut cx).is_none());
    assert_eq!(sent(&wire), before);

    keys(&mut cx, "enter");
    cx.update(stale);
    assert!(state(&pane, &mut cx).is_some());
    assert_eq!(sent(&wire), before);

    let breeze = target(4, &mut cx);
    pane.update(&mut cx, |pane, cx| {
        pane.menu.menu.borrow_mut().card.as_mut().unwrap().entries[4].disabled = true;
        cx.notify();
    });
    draw(&mut cx);
    accessible_node(&mut cx, "Breeze", "MenuItem", false, false);
    cx.update(&breeze);
    assert!(state(&pane, &mut cx).is_some());
    assert_eq!(sent(&wire), before);

    pane.update(&mut cx, |pane, _| {
        pane.menu.menu.borrow_mut().card.as_mut().unwrap().entries[4].disabled = false;
    });
    cx.update(breeze);
    assert!(state(&pane, &mut cx).is_none());
    assert_eq!(sent(&wire), before + 1);
    assert!(wire.last().ends_with(r#""key":"preset","value":"breeze"}"#));

    let mut disabled = saved("auto");
    disabled.enabled = false;
    pane.update(&mut cx, |pane, cx| {
        pane.receive(
            &super::page_tests::listing(wire.last_id(), vec![disabled]),
            cx,
        );
    });
    draw(&mut cx);
    accessible_node(&mut cx, "Icon set: Automatic", "Button", false, false);
}
