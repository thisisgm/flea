//! Choices with reused swatch symbols keep their visible labels.
use super::super::page_tests::CHECKSUMS;
use super::{draw, drawn, index_of, opened_from, plugin_from};
use gpui::{Modifiers, TestAppContext};

#[gpui::test]
fn mixed_checksums_options_render_as_labelled_chips(cx: &mut TestAppContext) {
    let mixed = CHECKSUMS.replacen(
        r#""label":"SHA-1"}"#,
        r##""label":"SHA-1","swatch":"#3584E4"}"##,
        1,
    );
    assert_labelled_choices(cx, &mixed);
}

#[gpui::test]
fn duplicate_swatch_colors_render_as_labelled_chips(cx: &mut TestAppContext) {
    let duplicate = CHECKSUMS
        .replace(
            r#""label":"SHA-1"}"#,
            r##""label":"SHA-1","swatch":"#e05d44"}"##,
        )
        .replace(
            r#""label":"MD5"}"#,
            r##""label":"MD5","swatch":"#E05D44"}"##,
        );
    assert_labelled_choices(cx, &duplicate);
}

fn assert_labelled_choices(cx: &mut TestAppContext, manifest: &str) {
    let plugin = plugin_from(manifest, Some(r#"{"sum":"sha1"}"#));
    let (pane, wire, mut cx) = opened_from(cx, plugin, 462., 700.);
    let index = index_of(&pane, &mut cx, "mtorvik.checksums:sum");
    assert!(drawn(&pane, &mut cx, &format!("strip:{index}")).is_none());
    cx.simulate_accessibility_activation();
    draw(&mut cx);
    cx.update(|window, _| {
        use flea::jsondoc::{self, Json};

        let tree = jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree.get("nodes").and_then(Json::as_object).unwrap();
        for label in ["SHA-256", "SHA-1", "MD5"] {
            assert!(
                nodes.iter().any(|(_, node)| {
                    node.get("aria")
                        .and_then(|aria| aria.get("label"))
                        .and_then(Json::as_str)
                        == Some(label)
                }),
                "missing {label}"
            );
        }
    });
    let before = wire.lines.borrow().len();
    for option in 0..3 {
        assert!(drawn(&pane, &mut cx, &format!("chip-all:{index}:{option}")).is_some());
    }
    let chip = drawn(&pane, &mut cx, &format!("chip-all:{index}:2")).unwrap();
    cx.simulate_click(chip.center(), Modifiers::none());
    assert_eq!(wire.lines.borrow().len(), before + 1);
    assert!(wire.last().ends_with(r#""key":"sum","value":"md5"}"#));
}
