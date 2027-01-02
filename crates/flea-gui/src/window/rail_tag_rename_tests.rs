//! Issue #340: sidebar inline tag rename (F2 + context menu), Settings tag editor, and surface propagation.
use super::*;
use crate::g2::open_with_properties::{
    properties::Properties,
    shell::{Block, Fact},
};
use crate::g2::settings_pages::{
    panel::Panel,
    seams::{Facts, MemoryStore},
};
use flea::{
    jsondoc::{self, Json},
    ui_logic_context_menus::{places, Text},
    ui_logic_rail_places::{tagnames, tags},
    ui_logic_settings_pages::rows::Kind as SettingsKind,
};

fn setup_tags(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    let prod = producer(shell, cx);
    prod.update(cx, |prod, cx| {
        prod.places
            .update(cx, |places, _| places.exe = "/bin/false".into());
        prod.fixture_home("/fixture", "", cx);
        let mut used = [false; 7];
        used[0] = true;
        used[4] = true;
        prod.tags_seen(&used, cx);
    });
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let mut state = flea::uischema::defaults();
            let patch = jsondoc::parse(r#"{"places":{"showTags":true}}"#).unwrap();
            state = flea::uistate::patched(&state, &patch).unwrap();
            shell.apply_settings(state, window, cx);
        });
    });
    frame(cx);
    prod.read_with(cx, |prod, _| {
        prod.entries()
            .iter()
            .position(|entry| entry.group == Group::Tag && entry.tag == Some("Red"))
            .expect("Red tag row present")
    })
}

#[gpui::test]
fn f2_renames_sidebar_tag_and_clearing_restores_default_keeping_xattr_key_immutable(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(false, cx);
    let red_idx = setup_tags(&shell, &mut cx);
    let prod = producer(&shell, &mut cx);

    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    prod.update(&mut cx, |prod, cx| prod.set_cursor(red_idx, cx));
    frame(&mut cx);

    // Rename Red -> Urgent via F2
    cx.simulate_keystrokes("f2");
    frame(&mut cx);
    assert_eq!(prod.read_with(&cx, |p, _| p.rename_index()), Some(red_idx));
    cx.simulate_input("Urgent");
    cx.simulate_keystrokes("enter");
    frame(&mut cx);

    prod.read_with(&cx, |p, _| {
        let entry = p.entry(red_idx).expect("Red tag row remains");
        assert_eq!(
            entry.tag,
            Some("Red"),
            "canonical xattr key stays immutable"
        );
        assert_eq!(entry.label, "Urgent");
        assert_eq!(entry.label_key, "");
    });
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell
                .launch
                .settings
                .data
                .get("tagNames")
                .and_then(|m| m.get("red"))
                .and_then(Json::as_str),
            Some("Urgent")
        );
    });

    // Clear to empty via F2 + Backspace + Enter -> restores default localized colour name
    prod.update(&mut cx, |prod, cx| prod.set_cursor(red_idx, cx));
    cx.simulate_keystrokes("f2");
    frame(&mut cx);
    cx.simulate_keystrokes("backspace");
    cx.simulate_keystrokes("enter");
    frame(&mut cx);

    prod.read_with(&cx, |p, _| {
        let entry = p.entry(red_idx).expect("Red tag row remains");
        assert_eq!(entry.tag, Some("Red"));
        assert_eq!(entry.label, "");
        assert_eq!(entry.label_key, "places.tag.red");
    });
    shell.read_with(&cx, |shell, _| {
        assert_eq!(
            shell
                .launch
                .settings
                .data
                .get("tagNames")
                .and_then(|m| m.get("red")),
            None
        );
    });
}

#[gpui::test]
fn sidebar_tag_context_menu_renames_and_resets_and_propagates_to_menus_properties_and_search(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(false, cx);
    let red_idx = setup_tags(&shell, &mut cx);
    let prod = producer(&shell, &mut cx);
    let red_entry = prod.read_with(&cx, |p, _| p.entry(red_idx).unwrap());

    // Default tag menu has Rename only
    shell.read_with(&cx, |shell, _| {
        let (key, rows) = shell.tag_place_menu(&red_entry).expect("tag menu");
        assert_eq!(key, "tag:Red");
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_ref()).collect();
        assert_eq!(ids, ["renameTag"]);
    });

    // Rename via Shell helper (as context menu or Settings does)
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.rename_tag(0, "Red", "Priority", window, cx);
        });
    });
    frame(&mut cx);

    // Customized tag menu has Rename + Reset Name
    let updated_entry = prod.read_with(&cx, |p, _| p.entry(red_idx).unwrap());
    shell.read_with(&cx, |shell, _| {
        let (_, rows) = shell.tag_place_menu(&updated_entry).expect("tag menu");
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_ref()).collect();
        assert_eq!(ids, ["renameTag", "resetTag"]);

        // Context menu tag submenu carries custom name with unchanged slot
        let submenu = flea::ui_logic_context_menus::flyouts::tag_entries_named(&shell.tag_names());
        assert_eq!(submenu[0].tag, Some(1));
        assert_eq!(submenu[0].label, Some(Text::Data("Priority".into())));
        assert_eq!(submenu[1].label, Some(Text::Key("places.tag.orange")));

        // Properties tag chips carry canonical key for colour dot + custom display label
        let mut props = Properties::open(9, 1, &[0], 0).0;
        props.set_tag_names(shell.tag_names());
        props.reply(
            &shell.locale.catalog,
            &jsondoc::parse(r#"{"op":"snapshot","id":9,"ok":true}"#).unwrap(),
        );
        let reply = jsondoc::parse(
            r#"{"op":"properties","id":9,"ok":true,"path":"/fx/a.txt","kind":"File","bytes":1,"modified":0,"mode":"0644","owner":"gm","uid":1000,"gid":1000,"tags":["Red","Blue","Foreign"]}"#,
        )
        .unwrap();
        props.reply(&shell.locale.catalog, &reply);
        let card = props.card(&shell.locale.catalog);
        let tags_fact = card
            .body
            .iter()
            .find_map(|block| match block {
                Block::Facts(facts) => facts.iter().find_map(|fact| match fact {
                    Fact::Tags { tags, .. } => Some(tags.clone()),
                    _ => None,
                }),
                _ => None,
            })
            .expect("tags fact present");
        assert_eq!(tags_fact[0].key, "Red");
        assert_eq!(tags_fact[0].label, "Priority");
        assert_eq!(tags_fact[1].key, "Blue");
        assert_eq!(tags_fact[1].label, "Blue");
        assert_eq!(tags_fact[2].key, "Foreign");
        assert_eq!(tags_fact[2].label, "Foreign");

        // Search chip + custom-name wire translation
        let chip = tagnames::search_tag_chip("tag:Red", &shell.tag_names(), &shell.locale.catalog)
            .expect("search tag chip");
        assert_eq!(chip.slot, 0);
        assert_eq!(chip.label, "Priority");
        assert_eq!(
            tagnames::resolve_search_query(
                "tag:Priority report",
                &shell.tag_names(),
                &shell.locale.catalog,
            ),
            "tag:Red report"
        );
    });

    // Reset via place choice restores default
    assert_eq!(
        places::place_choice("resetTag", "tag:Red"),
        places::PlaceChoice::ResetTag("Red".into())
    );
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.rename_tag(0, "Red", "", window, cx);
        });
    });
    frame(&mut cx);
    prod.read_with(&cx, |p, _| {
        assert_eq!(p.entry(red_idx).unwrap().label, "");
    });
}

#[test]
fn settings_places_tag_names_edit_and_reset_to_default() {
    let catalog = crate::row::fit_tests::catalog("en");
    let store = MemoryStore::new(Json::Obj(Vec::new()));
    let mut panel = Panel::new(Box::new(store), Facts::default(), catalog);
    panel.show_section("places");
    let tag_rows: Vec<(usize, String)> = panel
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.kind == SettingsKind::TagName)
        .map(|(at, row)| (at, row.id.clone()))
        .collect();
    assert_eq!(tag_rows.len(), tags::NAMES.len());
    assert_eq!(tag_rows[0].1, "tagNames.red");
    assert_eq!(tag_rows[6].1, "tagNames.gray");

    let red_row = tag_rows[0].0;
    panel.begin_tag_edit(red_row);
    assert!(panel.editing_tag());
    panel.tag_draft_changed("  Sprint 42\n ".into());
    panel.commit_tag_edit();
    assert!(!panel.editing_tag());
    assert_eq!(
        panel
            .document()
            .get("tagNames")
            .and_then(|m| m.get("red"))
            .and_then(Json::as_str),
        Some("Sprint 42")
    );
    assert_eq!(
        panel.rows[red_row].value.resolve(&panel.catalog),
        "Sprint 42"
    );

    // Reset to default clears the custom label
    panel.reset_tag_name(0);
    assert_eq!(panel.rows[red_row].value.resolve(&panel.catalog), "");
}
