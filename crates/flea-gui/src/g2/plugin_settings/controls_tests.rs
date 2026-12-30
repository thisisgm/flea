// Plugin rows under the real Settings parent: vim keys walk the list, a text field edits by keyboard, and a number steps both ways.
use super::{
    field_edit_tests::{greeter, page_of},
    page::{Card, Key, PluginsPage},
    page_tests::{english, go, listing, opened, Recorder},
    seam::Tokens,
    view::PluginsPane,
};
use crate::g2::settings_pages::{Facts, MemoryStore, Panel, SettingsView};
use flea::theme::ratio;
use flea::ui_logic_plugin_settings::schema::Value;
use gpui::{AppContext, Entity, TestAppContext, VisualTestContext};
use std::rc::Rc;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx));
}

fn mounted(cx: &mut TestAppContext) -> (Entity<PluginsPane>, Rc<Recorder>, VisualTestContext) {
    let wire = Rc::new(Recorder::default());
    let sent = wire.clone();
    let (view, mut cx) = cx.add_window_view(move |window, cx| {
        let tokens = Tokens::interim(&crate::list::Palette::inherited(
            &window.text_style(),
            crate::palette::Theme::default(),
        ));
        let plugin = cx.new(|cx| PluginsPane::new(english(), sent, tokens, 8., cx));
        plugin.update(cx, |plugin, cx| {
            plugin.receive(&listing(1, vec![greeter(true)]), cx)
        });
        let mut panel = Panel::new(
            Box::new(MemoryStore::new(flea::jsondoc::parse("{}").unwrap())),
            Facts::default(),
            english(),
        );
        panel.show_section("plugins");
        let mut view = SettingsView::new(panel, cx);
        view.plugins = Some(plugin);
        window.focus(&view.focus, cx);
        view
    });
    draw(&mut cx);
    let plugin = view.read_with(&cx, |view, _| view.plugins.clone().unwrap());
    (plugin, wire, cx)
}

fn at(entity: &Entity<PluginsPane>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        let page = entity.read(cx).page();
        page.rows()[page.cursor().unwrap()].id().to_string()
    })
}

#[gpui::test]
fn vim_keys_walk_the_list_and_type_inside_the_edit_card(cx: &mut TestAppContext) {
    let (entity, wire, mut cx) = mounted(cx);
    assert_eq!(at(&entity, &mut cx), "plugins.installed");
    cx.simulate_keystrokes("j");
    assert_eq!(at(&entity, &mut cx), "mtorvik.greeter");
    cx.simulate_keystrokes("k j enter");
    draw(&mut cx);
    assert_eq!(at(&entity, &mut cx), "mtorvik.greeter:enabled");
    cx.simulate_keystrokes("j");
    assert_eq!(at(&entity, &mut cx), "mtorvik.greeter:greeting");
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    cx.update(|_, cx| {
        let plugin = entity.read(cx);
        assert_eq!(
            plugin.editor.entry.text, "Hi",
            "the shared editor opens seeded with the stored value"
        );
        assert!(matches!(
            plugin.page().card(),
            Card::Edit { text, .. } if text.as_str() == "Hi"
        ));
    });
    cx.simulate_keystrokes("space h l space j k");
    let text = cx.update(|_, cx| match entity.read(cx).page().card() {
        Card::Edit { text, .. } => text.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(text, "Hi hl jk", "inside the card every letter is text");
    cx.simulate_keystrokes("enter");
    let last = wire.last();
    assert!(
        last.ends_with(r#""key":"greeting","value":"Hi hl jk"}"#),
        "{last}"
    );
    let id = wire.last_id();
    let reply = flea::ui_logic_plugin_settings::wire::outcome_line(
        &flea::ui_logic_plugin_settings::wire::Outcome {
            id,
            op: "set".into(),
            plugin: "mtorvik.greeter".into(),
            error: None,
            version: String::new(),
        },
    );
    cx.update(|_, cx| {
        entity.update(cx, |plugin, cx| plugin.receive(&reply, cx));
        assert_eq!(entity.read(cx).page().card(), &Card::None);
    });
}

fn times_index(page: &PluginsPage) -> usize {
    page.rows()
        .iter()
        .position(|r| r.id() == "mtorvik.greeter:times")
        .expect("the times row is on the page")
}

#[test]
fn a_number_steps_down_and_up_from_its_buttons_and_stops_at_its_ends() {
    let wire = Recorder::default();
    let mut page = page_of(&wire, true);
    let times = times_index(&page);
    let sent = wire.lines.borrow().len();
    page.nudge(times, true, &wire);
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "plus at the maximum sends nothing"
    );
    page.nudge(times, false, &wire);
    assert!(
        wire.last().ends_with(r#""key":"times","value":2}"#),
        "{}",
        wire.last()
    );
    let wire = Recorder::default();
    let mut plugin = greeter(true);
    for (key, value) in &mut plugin.settings {
        if key.as_str() == "times" {
            *value = Value::Int(1);
        }
    }
    let mut page = opened(&wire, vec![plugin]);
    go(&mut page, &wire, "mtorvik.greeter");
    page.key(Key::Enter, &wire);
    let times = times_index(&page);
    let sent = wire.lines.borrow().len();
    page.nudge(times, false, &wire);
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "minus at the minimum sends nothing"
    );
    page.nudge(times, true, &wire);
    assert!(
        wire.last().ends_with(r#""key":"times","value":2}"#),
        "{}",
        wire.last()
    );
    let wire = Recorder::default();
    let mut page = page_of(&wire, false);
    let times = times_index(&page);
    let sent = wire.lines.borrow().len();
    page.nudge(times, true, &wire);
    page.nudge(times, false, &wire);
    assert_eq!(
        wire.lines.borrow().len(),
        sent,
        "a greyed number never steps"
    );
    assert_eq!(page.key(Key::Escape, &wire), super::seam::Effect::None);
}

#[test]
fn the_focused_row_lifts_its_quiet_inks_against_the_focus_ground() {
    for theme in [
        crate::palette::Theme::default(),
        crate::palette::Theme::from_text(crate::window::settings::ink_tests::SPLIT),
    ] {
        let palette = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
        let rest = Tokens::on_surface(&palette, theme);
        let lifted = rest.focused_row();
        let color = crate::palette::color;
        let ground = rest.focus_ground_solid();
        let surface = color(rest.row_ground(false));
        let hover = color(rest.hover()).over(surface).quantized();
        for (ink, ground) in [
            (rest.muted, surface),
            (rest.muted, hover),
            (lifted.muted, ground),
        ] {
            assert!(ratio(color(ink).quantized(), ground) >= 5.55);
        }
        assert!(ratio(color(lifted.muted_frame).quantized(), ground) >= 3.7);
        assert_eq!(
            (lifted.fg, lifted.surface, lifted.accent),
            (rest.controls.bright, rest.surface, rest.accent)
        );
    }
}
