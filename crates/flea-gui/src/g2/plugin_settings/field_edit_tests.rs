// A schema text field opens an Edit card that types, commits through set, and cancels on Escape.
use super::page::{Card, Key, PluginsPage};
use super::page_tests::{go, opened, Recorder};
use flea::ui_logic_plugin_settings::manifest;
use flea::ui_logic_plugin_settings::schema;
use flea::ui_logic_plugin_settings::wire::{Plugin, Source};

const GREETER: &str = r#"{"schemaVersion":1,"id":"mtorvik.greeter","name":"Greeter","version":"0.1.0",
"author":"mtorvik","license":"MIT","description":"Greets the folder you are in.",
"kinds":["menu-action"],"entryPoints":{"run":"bin/flea-greeter"},
"menuActions":[{"id":"greet","label":"Greet","glyph":"hash","when":{"minItems":1}}],
"access":["selection"],
"schema":[{"key":"greeting","type":"string","label":"Greeting","placeholder":"Hello","defaultValue":"Hi"},
{"key":"times","type":"integer","label":"Times","min":1,"max":3,"step":1,"defaultValue":3}]}"#;

pub(super) fn greeter(enabled: bool) -> Plugin {
    let m = manifest::parse(GREETER, false).unwrap();
    let settings = schema::settings(&m.schema, None);
    Plugin {
        manifest: m,
        source: Source::Git("https://github.com/mtorvik/flea-greeter".into()),
        enabled,
        failure: None,
        mark_path: String::new(),
        settings,
        shelf: None,
    }
}

// The plugin's own page, opened from the list as Enter opens it.
pub(super) fn page_of(wire: &Recorder, enabled: bool) -> PluginsPage {
    let mut page = opened(wire, vec![greeter(enabled)]);
    go(&mut page, wire, "mtorvik.greeter");
    page.key(Key::Enter, wire);
    assert_eq!(page.title(), "Greeter");
    page
}

#[test]
fn enter_on_a_text_field_opens_its_edit_card_with_the_stored_value() {
    let wire = Recorder::default();
    let mut page = page_of(&wire, true);
    go(&mut page, &wire, "mtorvik.greeter:greeting");
    page.key(Key::Enter, &wire);
    assert_eq!(
        *page.card(),
        Card::Edit {
            id: "mtorvik.greeter:greeting".into(),
            label: "Greeting".into(),
            text: "Hi".into(),
            placeholder: "Hello".into(),
        }
    );
}

#[test]
fn typing_and_enter_commit_the_text_through_set() {
    let wire = Recorder::default();
    let mut page = page_of(&wire, true);
    let index = page
        .rows()
        .iter()
        .position(|r| r.id() == "mtorvik.greeter:greeting");
    page.click(index.unwrap(), &wire);
    page.key(Key::Backspace, &wire);
    page.key(Key::Backspace, &wire);
    page.key(Key::Text("Hey there".into()), &wire);
    page.key(Key::Enter, &wire);
    assert_eq!(*page.card(), Card::None);
    let last = wire.last();
    assert!(last.contains(r#""op":"set""#), "{last}");
    assert!(
        last.ends_with(r#""plugin":"mtorvik.greeter","key":"greeting","value":"Hey there"}"#),
        "{last}"
    );
}

#[test]
fn escape_cancels_the_edit_without_a_request() {
    let wire = Recorder::default();
    let mut page = page_of(&wire, true);
    go(&mut page, &wire, "mtorvik.greeter:greeting");
    page.key(Key::Enter, &wire);
    let sent = wire.lines.borrow().len();
    page.key(Key::Text("x".into()), &wire);
    page.key(Key::Escape, &wire);
    assert_eq!(*page.card(), Card::None);
    assert_eq!(wire.lines.borrow().len(), sent, "Escape sends nothing");
    assert_eq!(
        page.title(),
        "Greeter",
        "Escape closes the card, not the page"
    );
}

#[test]
fn a_disabled_plugin_text_field_opens_no_card() {
    let wire = Recorder::default();
    let mut page = page_of(&wire, false);
    let index = page
        .rows()
        .iter()
        .position(|r| r.id() == "mtorvik.greeter:greeting");
    page.click(index.unwrap(), &wire);
    assert_eq!(*page.card(), Card::None);
}
