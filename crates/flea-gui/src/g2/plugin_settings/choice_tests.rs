//! A choice with many options or color dots wraps whole chips under its label, inside the pane at any width.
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

pub(super) const EXAMPLE: &str =
    include_str!("../../../../../examples/plugins/file-icons/manifest.json");
pub(super) const COLOR: &str = "example.file-icons:color";

fn icons_plugin() -> Plugin {
    plugin_from(EXAMPLE, None)
}

// The plugin from a manifest's text, with its stored settings when given.
pub(super) fn plugin_from(text: &str, stored: Option<&str>) -> Plugin {
    let manifest = manifest::parse(text, false).expect("the test manifest is valid");
    let stored = stored.map(|s| flea::jsondoc::parse(s).expect("the stored settings parse"));
    let settings = schema::settings(&manifest.schema, stored.as_ref());
    Plugin {
        manifest,
        source: Source::Folder("/plugins/file-icons".into()),
        enabled: true,
        failure: None,
        mark_path: String::new(),
        settings,
        shelf: None,
    }
}

pub(super) fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

// The Icons page opened from the list, in a pane of the given width.
fn opened(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<PluginsPane>, Rc<Recorder>, &mut VisualTestContext) {
    opened_from(cx, icons_plugin(), width, 1400.)
}

pub(super) fn opened_from(
    cx: &mut TestAppContext,
    plugin: Plugin,
    width: f32,
    height: f32,
) -> (Entity<PluginsPane>, Rc<Recorder>, &mut VisualTestContext) {
    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (pane, cx) = cx.add_window_view(move |window, cx| {
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        PluginsPane::new(english(), sent as Rc<dyn PluginsWire>, tokens, 8., cx)
    });
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| pane.read(cx).focus_handle().clone().focus(window, cx));
    let id = wire.last_id();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            pane.receive(&listing(id, vec![plugin]), cx);
            go(&mut pane.page, &wire, "example.file-icons");
            pane.key(Key::Enter, cx);
        })
    });
    draw(cx);
    (pane, wire, cx)
}

pub(super) fn drawn(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    id: &str,
) -> Option<Bounds<Pixels>> {
    pane.read_with(cx, |pane, _| pane.probe.bounds(id))
}

pub(super) fn index_of(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext, id: &str) -> usize {
    pane.read_with(cx, |pane, _| {
        pane.page().rows().iter().position(|row| row.id() == id)
    })
    .unwrap_or_else(|| panic!("no row {id}"))
}

// Every chip of a row is drawn whole, inside the pane, and the grid takes more than one line when it must.
fn chips_fit(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    row: &str,
    count: usize,
) -> usize {
    let frame = drawn(pane, cx, "pane").expect("the pane is drawn");
    let index = index_of(pane, cx, row);
    let mut lines = Vec::new();
    for n in 0..count {
        let chip = drawn(pane, cx, &format!("chip-all:{index}:{n}"))
            .unwrap_or_else(|| panic!("{row} chip {n}"));
        assert!(
            chip.left() >= frame.left() && chip.right() <= frame.right(),
            "{row} chip {n} at {chip:?} leaves the pane {frame:?}"
        );
        if !lines.contains(&chip.top()) {
            lines.push(chip.top());
        }
    }
    let line = drawn(pane, cx, &format!("row:{row}")).expect("the row is drawn");
    let grid = drawn(pane, cx, &format!("grid:{index}")).expect("the grid is drawn");
    assert!(
        grid.bottom() <= line.bottom(),
        "{row}: the grid sits inside its row"
    );
    lines.len()
}

#[gpui::test]
fn icon_sets_and_accents_wrap_as_whole_chips_at_the_board_and_a_narrow_width(
    cx: &mut TestAppContext,
) {
    let (pane, _, cx) = opened(cx, 462.);
    let sets = chips_fit(&pane, cx, "example.file-icons:preset", 13);
    let accents = chips_fit(&pane, cx, "example.file-icons:color", 13);
    assert!(
        sets >= 2 && accents >= 2,
        "thirteen sets and thirteen accents need more than one line"
    );
    let variant = index_of(&pane, cx, "example.file-icons:variant");
    assert!(
        drawn(&pane, cx, &format!("grid:{variant}")).is_none(),
        "three plain options stay beside the label"
    );
    let row = drawn(&pane, cx, "row:example.file-icons:variant").expect("the variant row is drawn");
    let chip = drawn(&pane, cx, &format!("chip-all:{variant}:2")).expect("the Light chip is drawn");
    assert!(
        chip.top() >= row.top() && chip.bottom() <= row.bottom(),
        "an inline chip sits on its label line"
    );

    cx.simulate_resize(size(px(300.), px(1400.)));
    draw(cx);
    let narrow = chips_fit(&pane, cx, "example.file-icons:preset", 13);
    assert!(
        narrow > sets,
        "a narrower pane wraps onto more lines: {narrow} against {sets}"
    );
    chips_fit(&pane, cx, "example.file-icons:color", 13);
}

#[gpui::test]
fn keys_and_clicks_pick_an_icon_set_from_the_grid(cx: &mut TestAppContext) {
    let (pane, wire, cx) = opened(cx, 462.);
    cx.update(|_, cx| {
        pane.update(cx, |pane, _| {
            go(&mut pane.page, &wire, "example.file-icons:preset")
        })
    });
    cx.simulate_keystrokes("right");
    assert!(
        wire.last()
            .ends_with(r#""key":"preset","value":"desktop-apps"}"#),
        "{}",
        wire.last()
    );
    let index = index_of(&pane, cx, "example.file-icons:color");
    draw(cx);
    let purple =
        drawn(&pane, cx, &format!("chip-all:{index}:9")).expect("the Purple chip is drawn");
    cx.simulate_click(purple.center(), Modifiers::none());
    assert!(
        wire.last().ends_with(r#""key":"color","value":"purple"}"#),
        "{}",
        wire.last()
    );
}

#[gpui::test]
fn a_label_longer_than_the_pane_shortens_inside_it(cx: &mut TestAppContext) {
    let long = "Papirus with a much longer name than any pane ".repeat(6);
    let text = EXAMPLE.replace(
        r#""label": "Papirus"}"#,
        &format!(r#""label": "{}"}}"#, long.trim()),
    );
    assert_ne!(text, EXAMPLE, "the label was lengthened");
    let (pane, _, cx) = opened_from(cx, plugin_from(&text, None), 300., 1400.);
    chips_fit(&pane, cx, "example.file-icons:preset", 13);
}

#[gpui::test]
fn a_click_between_or_under_the_chips_picks_nothing(cx: &mut TestAppContext) {
    let (pane, wire, cx) = opened(cx, 462.);
    let index = index_of(&pane, cx, COLOR);
    let grid = drawn(&pane, cx, &format!("grid:{index}")).expect("the accent grid is drawn");
    let sent = wire.lines.borrow().len();
    let gaps = [
        point(grid.left() + px(2.), grid.top() + px(2.)),
        point(grid.left() + px(2.), grid.bottom() - px(2.)),
        point(grid.right() - px(2.), grid.bottom() - px(2.)),
    ];
    for at in gaps {
        cx.simulate_click(at, Modifiers::none());
        draw(cx);
    }
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "no pick was sent: {:?}",
        wire.lines.borrow().last()
    );
}
