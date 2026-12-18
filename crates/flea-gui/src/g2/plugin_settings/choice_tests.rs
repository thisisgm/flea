//! A choice with many options or color dots wraps whole chips under its label, inside the pane at any width.
use super::page::Key;
use super::page_tests::{english, go, listing, Recorder};
use super::seam::{PluginsWire, Tokens};
use super::view::PluginsPane;
use flea::ui_logic_plugin_settings::{
    manifest, schema,
    wire::{Plugin, Source},
};
use gpui::{px, size, Bounds, Entity, Pixels, TestAppContext, VisualTestContext};
use std::rc::Rc;

const EXAMPLE: &str = include_str!("../../../../../examples/plugins/file-icons/manifest.json");

fn icons_plugin() -> Plugin {
    let manifest = manifest::parse(EXAMPLE, false).expect("the example manifest is valid");
    let settings = schema::settings(&manifest.schema, None);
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

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

// The File Icons page opened from the list, in a pane of the given width.
fn opened(
    cx: &mut TestAppContext,
    width: f32,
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
    cx.simulate_resize(size(px(width), px(1400.)));
    cx.update(|window, cx| pane.read(cx).focus_handle().clone().focus(window, cx));
    let id = wire.last_id();
    cx.update(|_, cx| {
        pane.update(cx, |pane, cx| {
            pane.receive(&listing(id, vec![icons_plugin()]), cx);
            go(&mut pane.page, &wire, "example.file-icons");
            pane.key(Key::Enter, cx);
        })
    });
    draw(cx);
    (pane, wire, cx)
}

fn drawn(
    pane: &Entity<PluginsPane>,
    cx: &mut VisualTestContext,
    id: &str,
) -> Option<Bounds<Pixels>> {
    pane.read_with(cx, |pane, _| pane.probe.bounds(id))
}

fn index_of(pane: &Entity<PluginsPane>, cx: &mut VisualTestContext, id: &str) -> usize {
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
        let chip = drawn(pane, cx, &format!("chip:{index}:{n}"))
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
    let sets = chips_fit(&pane, cx, "example.file-icons:preset", 12);
    let accents = chips_fit(&pane, cx, "example.file-icons:color", 13);
    assert!(
        sets >= 2 && accents >= 2,
        "twelve sets and thirteen accents need more than one line"
    );
    let variant = index_of(&pane, cx, "example.file-icons:variant");
    assert!(
        drawn(&pane, cx, &format!("grid:{variant}")).is_none(),
        "three plain options stay beside the label"
    );
    let row = drawn(&pane, cx, "row:example.file-icons:variant").expect("the variant row is drawn");
    let chip = drawn(&pane, cx, &format!("chip:{variant}:2")).expect("the Light chip is drawn");
    assert!(
        chip.top() >= row.top() && chip.bottom() <= row.bottom(),
        "an inline chip sits on its label line"
    );

    cx.simulate_resize(size(px(300.), px(1400.)));
    draw(cx);
    let narrow = chips_fit(&pane, cx, "example.file-icons:preset", 12);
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
    let purple = drawn(&pane, cx, &format!("chip:{index}:9")).expect("the Purple chip is drawn");
    cx.simulate_click(purple.center(), gpui::Modifiers::none());
    assert!(
        wire.last().ends_with(r#""key":"color","value":"purple"}"#),
        "{}",
        wire.last()
    );
}
