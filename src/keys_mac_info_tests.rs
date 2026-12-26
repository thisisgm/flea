use super::*;

fn chord(key: &'static str, modifiers: u8) -> Input<'static> {
    Input {
        key,
        modifiers,
        ..Default::default()
    }
}

// Omarchy binds SUPER+I to the input language, so the Mac preset's Get info reads Cmd as Ctrl.
#[test]
fn mac_get_info_is_ctrl_i_in_the_window_only() {
    let gui = |preset, input| lookup(preset, Context::Listing, Frontend::Gui, input);
    assert_eq!(gui("mac", chord("I", CONTROL)), Match::Action("properties"));
    assert_eq!(gui("mac", chord("i", CONTROL)), Match::Action("properties"));
    assert_eq!(gui("mac", chord("I", SUPER)), Match::Unbound);
    for preset in ["default", "vim", "windows", "commander"] {
        assert_eq!(gui(preset, chord("I", CONTROL)), Match::Unbound, "{preset}");
    }
    // A terminal sends Ctrl+I as Tab, so the TUI keeps i and binds neither chord.
    for modifiers in [CONTROL, SUPER] {
        assert_eq!(
            lookup(
                "mac",
                Context::Listing,
                Frontend::Tui,
                chord("I", modifiers)
            ),
            Match::Unbound
        );
    }
}

#[test]
fn every_properties_row_prints_the_cards_word() {
    let rows: Vec<_> = PRESET_KEYS
        .iter()
        .filter(|row| row.action == "properties")
        .collect();
    assert_eq!(
        rows.iter()
            .map(|row| (row.preset, row.keys, row.frontend))
            .collect::<Vec<_>>(),
        [
            ("mac", "ctrl-i", "gui"),
            ("windows", "alt-return", "all"),
            ("windows", "alt-enter", "all")
        ]
    );
    assert!(rows
        .iter()
        .all(|row| row.label_key == "keys.action.properties"));
    let catalog =
        crate::jsondoc::parse(include_str!("../i18n/en/flea.json")).expect("English catalog");
    let word = |key| catalog.get(key).and_then(|value| value.as_str());
    assert_eq!(word("keys.action.properties"), Some("Properties"));
    assert_eq!(word("keys.action.properties"), word("properties.title"));
    assert_eq!(word("keys.action.properties"), word("menu.row.properties"));
}
