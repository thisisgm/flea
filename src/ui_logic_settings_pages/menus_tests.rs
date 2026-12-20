use super::*;
use crate::{jsondoc::Json, ui_logic_settings_pages::rows::focusable};

#[test]
fn settings_menus_has_eight_switches_and_the_locked_open_row() {
    let hidden = super::super::pages::hidden(&crate::uischema::defaults());
    let rows = rows(&hidden, false);
    assert_eq!(
        rows.iter()
            .filter(|row| focusable(row))
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        [
            "delete",
            "openTerminal",
            "openAgent",
            "run",
            "moveto",
            "copyAs",
            "actions",
            "keyHints"
        ]
    );
    assert_eq!(
        rows.iter()
            .filter(|row| row.on)
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        ["actions"]
    );
    assert_eq!(rows.last().unwrap().kind, Kind::Lock);
    assert_eq!(rows[0].role, Role::Error);
    assert!(!hidden.iter().any(|id| id == "placeMenu"));
}

#[test]
fn custom_actions_switch_round_trips_the_shipped_menu() {
    let shipped = super::super::pages::hidden(&crate::uischema::defaults());
    let row = rows(&shipped, false)
        .into_iter()
        .find(|row| row.id == ACTIONS)
        .unwrap();
    assert_eq!(row.ids, [ACTIONS]);
    assert!(row.on);
    let off = toggle(&shipped, &row.ids);
    assert!(is_hidden(&off, ACTIONS));
    assert!(is_hidden(&off, "runScript"));
    assert_eq!(toggle(&off, &row.ids), shipped);
}

#[test]
fn mixed_group_stays_mixed_until_an_explicit_edit() {
    let hidden = vec!["copyto".into(), "cut".into()];
    let rows = rows(&hidden, true);
    let group = rows.iter().find(|row| row.id == "moveto").unwrap();
    assert!(!group.on);
    assert_eq!(group.value, Text::Key("settings.choice.custom"));
    assert_eq!(toggle(&hidden, &group.ids), ["cut"]);
    assert_eq!(
        toggle(&["cut".into()], &group.ids),
        ["cut", "moveto", "copyto"]
    );
    assert!(rows.iter().find(|row| row.id == "keyHints").unwrap().on);
}

#[test]
fn the_shipped_hidden_list_is_the_schema_default() {
    assert_eq!(
        crate::uischema::defaults()
            .get("menu")
            .and_then(|menu| menu.get("hidden"))
            .and_then(Json::as_array)
            .unwrap()
            .iter()
            .filter_map(Json::as_str)
            .collect::<Vec<_>>(),
        SHIPPED_HIDDEN
    );
}
