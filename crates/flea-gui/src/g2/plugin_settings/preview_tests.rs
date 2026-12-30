//! The Icons page's preview card: six captioned samples above Icon set, from rail to rail, drawn with the live
//! icons and following each answer.
use super::choice_tests::{draw, drawn, index_of, opened_from, plugin_from, EXAMPLE};
use super::view::PluginsPane;
use crate::g2::plugins::file_icons::install_for_test;
use flea::{jsondoc, ui_logic_plugin_settings::file_icons::FileIcons};
use gpui::{px, Entity, SharedString, TestAppContext, VisualTestContext};

const PRESET: &str = "example.file-icons:preset";

fn answer(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext, icons: &str) {
    let answer = jsondoc::parse(&format!(r#"{{"op":"file-icons","icons":{icons}}}"#))
        .expect("the answer parses");
    cx.update(|_, cx| {
        install_for_test(FileIcons::from_answers([&answer]), "", "", cx);
        pane.update(cx, |_, cx| cx.notify());
    });
    draw(cx);
}

fn previewed(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext) -> Vec<Option<String>> {
    pane.read_with(cx, |pane, _| {
        pane.previewed
            .iter()
            .map(|icon| icon.as_ref().map(SharedString::to_string))
            .collect()
    })
}

fn owned(icons: &[Option<&str>]) -> Vec<Option<String>> {
    icons.iter().map(|icon| icon.map(str::to_owned)).collect()
}

#[gpui::test]
fn the_strip_follows_each_answer_and_keeps_keys_and_scroll(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened_from(cx, plugin_from(EXAMPLE, None), 462., 1400.);
    let strip = drawn(&pane, &mut cx, "preview").expect("the strip is drawn");
    let preset = drawn(&pane, &mut cx, &format!("row:{PRESET}")).expect("Icon set is drawn");
    assert!(
        strip.bottom() <= preset.top(),
        "the strip sits above Icon set"
    );
    for n in 0..6 {
        let tile = drawn(&pane, &mut cx, &format!("preview:{n}")).expect("each sample is drawn");
        assert!(
            tile.left() >= strip.left() && tile.right() <= strip.right(),
            "sample {n}"
        );
    }
    assert_eq!(
        previewed(&pane, &mut cx),
        vec![None; 6],
        "built-in marks before any answer"
    );

    answer(
        &pane,
        &mut cx,
        r#"{"inode/directory":"/i/folder.svg","text/*":"text-x-generic","image/*":"image-x-generic",
           "application/pdf":"application-pdf","application/zip":"package-x-generic"}"#,
    );
    let first = owned(&[
        Some("/i/folder.svg"),
        Some("text-x-generic"),
        Some("image-x-generic"),
        Some("application-pdf"),
        None,
        Some("package-x-generic"),
    ]);
    assert_eq!(
        previewed(&pane, &mut cx),
        first,
        "a sample without an icon keeps its mark"
    );

    answer(
        &pane,
        &mut cx,
        r#"{"inode/directory":"/i/folder-red.svg","video/*":"/i/video.svg"}"#,
    );
    let second = owned(&[
        Some("/i/folder-red.svg"),
        None,
        None,
        None,
        Some("/i/video.svg"),
        None,
    ]);
    assert_eq!(
        previewed(&pane, &mut cx),
        second,
        "a new answer redraws the strip"
    );
    assert_eq!(
        drawn(&pane, &mut cx, "preview").map(|b| b.size),
        Some(strip.size),
        "the strip keeps its size"
    );

    // Keys step over the strip: it is no row, and the page does not scroll for it.
    let rows = pane.read_with(&cx, |pane, _| pane.page().rows().len());
    let enabled = index_of(&pane, &mut cx, "example.file-icons:enabled");
    cx.update(|_, cx| {
        pane.update(cx, |pane, _| {
            super::page_tests::go(&mut pane.page, &wire, "example.file-icons:enabled")
        })
    });
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    let (cursor, scroll) = pane.read_with(&cx, |pane, _| (pane.page().cursor(), pane.scroll));
    assert_eq!(cursor, Some(index_of(&pane, &mut cx, PRESET)));
    assert!(cursor > Some(enabled));
    assert_eq!(scroll, 0.);
    assert_eq!(
        pane.read_with(&cx, |pane, _| pane.page().rows().len()),
        rows
    );
    assert_eq!(
        drawn(&pane, &mut cx, "preview").map(|b| b.origin),
        Some(strip.origin),
        "focus never moves the strip"
    );
}

#[gpui::test]
fn a_plugin_that_is_off_previews_the_built_in_marks(cx: &mut TestAppContext) {
    let mut plugin = plugin_from(EXAMPLE, None);
    plugin.enabled = false;
    let (pane, _, mut cx) = opened_from(cx, plugin, 462., 1400.);
    answer(
        &pane,
        &mut cx,
        r#"{"inode/directory":"/i/folder.svg","text/*":"text-x-generic"}"#,
    );
    assert!(
        drawn(&pane, &mut cx, "preview").is_some(),
        "the strip still shows"
    );
    assert_eq!(previewed(&pane, &mut cx), vec![None; 6]);
}

// The card spans the rails in six equal columns, each a 32 px icon centered over its caption, on a borderless
// ground that is square at Sharp 0 and follows a rounded compositor.
#[gpui::test]
fn the_card_spans_the_rails_in_six_equal_captioned_columns(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened_from(cx, plugin_from(EXAMPLE, None), 462., 1400.);
    let near = |a: gpui::Pixels, b: gpui::Pixels| (a - b).abs() < px(0.6);
    for radius in [0., 8.] {
        cx.update(|_, cx| pane.update(cx, |pane, cx| pane.set_tokens(pane.tokens(), radius, cx)));
        draw(&mut cx);
        let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
        let card = drawn(&pane, &mut cx, "preview").expect("the card is drawn");
        assert!(
            near(card.left(), frame.left() + px(14.)),
            "left rail: {card:?}"
        );
        assert!(
            near(card.right(), frame.right() - px(14.)),
            "right rail: {card:?}"
        );
        let width = card.size.width / 6.;
        for n in 0..6 {
            let column =
                drawn(&pane, &mut cx, &format!("preview-column:{n}")).expect("each column");
            let tile = drawn(&pane, &mut cx, &format!("preview:{n}")).expect("each icon");
            let caption =
                drawn(&pane, &mut cx, &format!("preview-caption:{n}")).expect("each caption");
            assert!(
                near(column.size.width, width),
                "column {n} is a sixth: {column:?}"
            );
            assert_eq!(
                (tile.size.width, tile.size.height),
                (px(32.), px(32.)),
                "icon {n}"
            );
            assert!(
                near(tile.center().x, column.center().x),
                "icon {n} is centered"
            );
            assert!(
                near(caption.center().x, column.center().x),
                "caption {n} is centered"
            );
            assert!(
                caption.top() > tile.bottom(),
                "caption {n} sits under its icon"
            );
            assert!(caption.bottom() <= card.bottom() && tile.top() >= card.top());
        }
        cx.update(|window, _| {
            let factor = window.scale_factor();
            let card = card.scale(factor);
            let zero = px(0.).scale(factor);
            let quad = window
                .painted_quads()
                .into_iter()
                .find(|quad| quad.bounds == card)
                .expect("the card paints its ground");
            let widths = quad.border_widths;
            assert!(
                [widths.top, widths.right, widths.bottom, widths.left] == [zero; 4],
                "the card draws no border"
            );
            assert_eq!(
                quad.corner_radii.top_left,
                px(radius).scale(factor),
                "radius {radius}"
            );
        });
    }
}
