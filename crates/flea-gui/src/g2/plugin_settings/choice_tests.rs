//! A long choice shows its pick at the right rail, color dots line up as one borderless strip under the label, and
//! a few plain options stay beside the label, inside the pane at any width.
mod labels;
mod narrow;

use super::page::Key;
use super::page_tests::{english, go, listing, Recorder};
use super::seam::{PluginsWire, Tokens};
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::{
    manifest, schema,
    wire::{Plugin, Source},
};
use gpui::{point, px, size, Bounds, Entity, Modifiers, Pixels, TestAppContext, VisualTestContext};
use std::rc::Rc;

pub(in crate::g2) const EXAMPLE: &str =
    include_str!("../../../../../examples/plugins/file-icons/manifest.json");
pub(super) const COLOR: &str = "example.file-icons:color";
pub(in crate::g2) const PRESET: &str = "example.file-icons:preset";

fn icons_plugin() -> Plugin {
    Plugin {
        source: Source::Bundled,
        ..plugin_from(EXAMPLE, None)
    }
}

// The plugin from a manifest's text, with its stored settings when given.
pub(in crate::g2) fn plugin_from(text: &str, stored: Option<&str>) -> Plugin {
    let manifest = manifest::parse(text, false).expect("the test manifest is valid");
    let stored = stored.map(|s| flea::jsondoc::parse(s).expect("the stored settings parse"));
    let settings = schema::settings(&manifest.schema, stored.as_ref());
    Plugin {
        manifest,
        source: Source::Folder("/plugins/file-icons".into()),
        enabled: true,
        failure: None,
        identity: String::new(),
        mark_path: String::new(),
        settings,
        shelf: None,
    }
}

pub(in crate::g2) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    cx.run_until_parked();
}

// The Icons page opened from the list, in a pane of the given width.
pub(super) fn opened(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<PluginsPane>, Rc<Recorder>, VisualTestContext) {
    opened_from(cx, icons_plugin(), width, 1400.)
}

#[gpui::test]
fn bundled_icons_page_shows_source_and_omits_package_actions(cx: &mut TestAppContext) {
    use flea::ui_logic_plugin_settings::pages::{Row, REMOVE_ID, UPDATE_ID};
    let (pane, _, cx) = opened(cx, 500.);
    pane.read_with(&cx, |pane, _| {
        let rows = pane.page().rows();
        assert!(rows.iter().any(|row| matches!(
            row,
            Row::Fact { text, value } if text == "Source" && value == "Built-in"
        )));
        assert!(!rows
            .iter()
            .any(|row| matches!(row.id(), UPDATE_ID | REMOVE_ID)));
    });
}

pub(super) fn opened_from(
    cx: &mut TestAppContext,
    plugin: Plugin,
    width: f32,
    height: f32,
) -> (Entity<PluginsPane>, Rc<Recorder>, VisualTestContext) {
    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (pane, mut cx) = cx.add_window_view(move |window, cx| {
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        PluginsPane::new(english(), sent as Rc<dyn PluginsWire>, tokens, 8., cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        window.activate_window();
        pane.read(cx).focus_handle().clone().focus(window, cx);
    });
    let plugin_id = plugin.manifest.id.clone();
    let id = wire.last_id();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            pane.receive(&listing(id, vec![plugin]), cx);
            go(&mut pane.page, &wire, &plugin_id);
            pane.key(Key::Enter, cx);
        })
    });
    draw(&mut cx);
    (pane, wire, cx)
}

pub(in crate::g2) fn drawn(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    id: &str,
) -> Option<Bounds<Pixels>> {
    pane.read_with(cx, |pane, _| pane.probe.bounds(id))
}

pub(in crate::g2) fn index_of(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    id: &str,
) -> usize {
    pane.read_with(cx, |pane, _| {
        pane.page().rows().iter().position(|row| row.id() == id)
    })
    .unwrap_or_else(|| panic!("no row {id}"))
}

// Every cell of the strip is drawn whole inside the pane; returns the cells' boxes and how many lines they take.
fn strip_fits(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
) -> (Vec<Bounds<Pixels>>, usize) {
    let frame = drawn(pane, cx, "pane").expect("the pane is drawn");
    let index = index_of(pane, cx, COLOR);
    let mut lines = Vec::new();
    let cells: Vec<_> = (0..13)
        .map(|n| {
            let cell = drawn(pane, cx, &format!("chip-all:{index}:{n}"))
                .unwrap_or_else(|| panic!("accent cell {n}"));
            assert!(
                cell.left() >= frame.left() && cell.right() <= frame.right(),
                "accent cell {n} at {cell:?} leaves the pane {frame:?}"
            );
            if !lines.contains(&cell.top()) {
                lines.push(cell.top());
            }
            cell
        })
        .collect();
    let row = drawn(pane, cx, &format!("row:{COLOR}")).expect("the accent row is drawn");
    let strip = drawn(pane, cx, &format!("strip:{index}")).expect("the strip is drawn");
    assert!(
        strip.bottom() <= row.bottom(),
        "the strip sits inside its row"
    );
    (cells, lines.len())
}

#[gpui::test]
fn accents_line_up_as_one_strip_on_the_rails_and_wrap_whole_when_narrow(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let (cells, lines) = strip_fits(&pane, &mut cx);
    assert_eq!(
        lines, 1,
        "thirteen accents take one line at the board width"
    );
    let (first, last) = (cells[0], cells[12]);
    assert!(
        (first.left() - (frame.left() + px(14.))).abs() < px(0.6),
        "the strip starts on the left rail: {first:?} in {frame:?}"
    );
    assert!(
        (last.right() - (frame.right() - px(14.))).abs() < px(0.6),
        "the strip ends on the right rail: {last:?} in {frame:?}"
    );
    assert_eq!(first.size.width, first.size.height, "a cell is square");

    cx.simulate_resize(size(px(300.), px(1400.)));
    draw(&mut cx);
    let (_, narrow) = strip_fits(&pane, &mut cx);
    assert!(
        narrow >= 2,
        "a narrow pane wraps whole cells onto more lines"
    );
}

#[gpui::test]
fn icon_sets_show_one_pick_at_the_rail_and_variants_stay_inline(cx: &mut TestAppContext) {
    let (pane, _, mut cx) = opened(cx, 462.);
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let preset = index_of(&pane, &mut cx, PRESET);
    assert!(
        drawn(&pane, &mut cx, &format!("chip-all:{preset}:0")).is_none()
            && drawn(&pane, &mut cx, &format!("strip:{preset}")).is_none(),
        "the icon sets draw no chip wall"
    );
    let row = drawn(&pane, &mut cx, &format!("row:{PRESET}")).expect("the icon set row is drawn");
    let trigger = drawn(&pane, &mut cx, &format!("trigger:{preset}")).expect("the pick is drawn");
    assert!(
        (trigger.right() - (frame.right() - px(14.))).abs() < px(0.6),
        "the pick ends on the right rail: {trigger:?} in {frame:?}"
    );
    assert!(
        trigger.top() >= row.top() && trigger.bottom() <= row.bottom(),
        "the pick sits on its label line"
    );
    let variant = index_of(&pane, &mut cx, "example.file-icons:variant");
    let line =
        drawn(&pane, &mut cx, "row:example.file-icons:variant").expect("the variant row is drawn");
    let light =
        drawn(&pane, &mut cx, &format!("chip-all:{variant}:2")).expect("the Light chip is drawn");
    assert!(
        light.top() >= line.top() && light.bottom() <= line.bottom(),
        "three plain options stay beside the label"
    );
    assert!(drawn(&pane, &mut cx, &format!("trigger:{variant}")).is_none());
}

#[gpui::test]
fn arrows_step_the_icon_set_and_a_click_picks_an_accent(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened(cx, 462.);
    cx.update(|_, cx| pane.update(cx, |pane, _| go(&mut pane.page, &wire, PRESET)));
    cx.simulate_keystrokes("right");
    assert!(
        wire.last()
            .ends_with(r#""key":"preset","value":"desktop-apps"}"#),
        "{}",
        wire.last()
    );
    assert!(
        pane.read_with(&cx, |pane, _| pane.menu_state()).is_none(),
        "a step opens no menu"
    );
    let index = index_of(&pane, &mut cx, COLOR);
    draw(&mut cx);
    let purple =
        drawn(&pane, &mut cx, &format!("chip-all:{index}:9")).expect("the Purple cell is drawn");
    cx.simulate_click(purple.center(), Modifiers::none());
    assert!(
        wire.last().ends_with(r#""key":"color","value":"purple"}"#),
        "{}",
        wire.last()
    );
}

#[gpui::test]
fn a_pick_longer_than_the_pane_shortens_inside_it(cx: &mut TestAppContext) {
    let long = "Papirus with a much longer name than any pane ".repeat(6);
    let text = EXAMPLE.replace(
        r#""label": "Papirus"}"#,
        &format!(r#""label": "{}"}}"#, long.trim()),
    );
    assert_ne!(text, EXAMPLE, "the label was lengthened");
    let saved = plugin_from(&text, Some(r#"{"preset":"papirus"}"#));
    let (pane, _, mut cx) = opened_from(cx, saved, 300., 1400.);
    let frame = drawn(&pane, &mut cx, "pane").expect("the pane is drawn");
    let preset = index_of(&pane, &mut cx, PRESET);
    let trigger = drawn(&pane, &mut cx, &format!("trigger:{preset}")).expect("the pick is drawn");
    assert!(
        trigger.left() >= frame.left() && trigger.right() <= frame.right() - px(13.),
        "the pick {trigger:?} stays inside the pane {frame:?}"
    );
    strip_fits(&pane, &mut cx);
}

#[gpui::test]
fn a_click_between_or_under_the_cells_picks_nothing(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened(cx, 462.);
    let index = index_of(&pane, &mut cx, COLOR);
    let strip =
        drawn(&pane, &mut cx, &format!("strip:{index}")).expect("the accent strip is drawn");
    let (first, second) = (
        drawn(&pane, &mut cx, &format!("chip-all:{index}:0")).expect("the first cell"),
        drawn(&pane, &mut cx, &format!("chip-all:{index}:1")).expect("the second cell"),
    );
    assert!(
        second.left() > first.right() + px(2.),
        "the cells keep a gap"
    );
    let sent = wire.lines.borrow().len();
    let gaps = [
        point((first.right() + second.left()) / 2., first.center().y),
        point(strip.left() + px(2.), strip.bottom() - px(2.)),
        point(strip.right() - px(2.), strip.bottom() - px(2.)),
    ];
    for at in gaps {
        cx.simulate_click(at, Modifiers::none());
        draw(&mut cx);
    }
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "no pick was sent: {:?}",
        wire.lines.borrow().last()
    );
}

#[gpui::test]
fn compact_hit_floor_plugin_chips(cx: &mut TestAppContext) {
    let (pane, wire, mut cx) = opened(cx, 805.);
    let variant = index_of(&pane, &mut cx, "example.file-icons:variant");
    for body in [9, 10, 12, 14] {
        pane.update(&mut cx, |pane, cx| {
            pane.input_typeface = pane.input_typeface.clone().at_base(body);
            cx.notify();
        });
        draw(&mut cx);
        let metrics = crate::controls::SegmentMetrics::scaled(body as f32 / 14.);
        let hits: Vec<_> = pane.read_with(&cx, |pane, _| {
            (0..3)
                .map(|i| {
                    pane.probe
                        .clipped(&format!("chip-all:{variant}:{i}"))
                        .unwrap()
                })
                .collect()
        });
        let points = crate::controls::segment_hit_points(&hits, metrics.thumb_h);
        for (index, value) in [(1, "dark"), (2, "light")] {
            cx.simulate_click(points[index], Modifiers::none());
            assert!(
                wire.last()
                    .ends_with(&format!(r#""key":"variant","value":"{value}"}}"#)),
                "{}",
                wire.last()
            );
        }
    }
}
