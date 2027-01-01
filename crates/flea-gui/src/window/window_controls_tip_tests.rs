//! Live locale refresh for visible and mid-dwell main toolbar tooltips.
use super::*;

fn rendered_chrome_tip_text(cx: &mut VisualTestContext) -> String {
    let tip = cx.debug_bounds("chrome-tip").expect("chrome-tip");
    cx.update(|window, _| {
        window
            .rendered_texts()
            .iter()
            .find(|t| t.rows.iter().any(|r| tip.contains(&r.center())))
            .map(|t| t.text.to_string())
    })
    .expect("rendered tooltip text")
}

fn a11y_has_label(cx: &mut VisualTestContext, label: &str) -> bool {
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
        let tree = flea::jsondoc::parse(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let nodes = tree
            .get("nodes")
            .and_then(flea::jsondoc::Json::as_object)
            .unwrap();
        nodes.iter().any(|(_, n)| {
            n.get("aria")
                .and_then(|a| a.get("label"))
                .and_then(flea::jsondoc::Json::as_str)
                == Some(label)
        })
    })
}

#[gpui::test]
fn toolbar_tooltip_updates_on_live_locale_swap_visible_and_mid_dwell(cx: &mut TestAppContext) {
    let (shell, mut cx) = framed(cx, 14, LAYOUTS[0]);
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.set_a11y_inspected(true));
    draw(&mut cx);
    let slot = bounds_of(&shell, &mut cx, 2);
    let en = crate::path::chrome::action_label(&drive::catalog("en"), "search");
    cx.simulate_mouse_move(slot.center(), None, Modifiers::default());
    cx.advance_clock(Duration::from_millis(700));
    draw(&mut cx);
    assert!(a11y_has_label(&mut cx, &en));
    assert_eq!(rendered_chrome_tip_text(&mut cx), en);

    // Live locale swap while visible must update the rendered tooltip in place.
    let pseudo = drive::catalog("pseudo");
    let expected = crate::path::chrome::action_label(&pseudo, "search");
    assert_ne!(expected, en);
    shell.update(&mut cx, |shell, cx| {
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: 2,
                catalog: pseudo.clone(),
            },
            cx,
        )
    });
    draw(&mut cx);
    assert!(a11y_has_label(&mut cx, &expected));
    assert_eq!(rendered_chrome_tip_text(&mut cx), expected);

    // Swapping mid-dwell (before 700 ms) must open the tooltip in the new locale.
    cx.simulate_mouse_move(point(px(200.), px(300.)), None, Modifiers::default());
    draw(&mut cx);
    assert!(cx.debug_bounds("chrome-tip").is_none());
    let en_cat = drive::catalog("en");
    shell.update(&mut cx, |shell, cx| {
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: 3,
                catalog: en_cat,
            },
            cx,
        )
    });
    draw(&mut cx);
    let slot = bounds_of(&shell, &mut cx, 2);
    cx.simulate_mouse_move(slot.center(), None, Modifiers::default());
    cx.advance_clock(Duration::from_millis(250));
    shell.update(&mut cx, |shell, cx| {
        shell.apply_locale(
            crate::window::locale::Snapshot {
                revision: 4,
                catalog: pseudo,
            },
            cx,
        )
    });
    draw(&mut cx);
    assert!(cx.debug_bounds("chrome-tip").is_none());
    cx.advance_clock(Duration::from_millis(500));
    draw(&mut cx);
    assert_eq!(rendered_chrome_tip_text(&mut cx), expected);
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
