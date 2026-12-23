use super::*;

// Vim's own letters lead: dd cuts, D trashes and u undoes there and nowhere else.
#[test]
fn the_sheet_and_the_menu_name_vims_own_letters_only_in_vim() {
    let map = Map::load();
    let row = |action: &str| ROWS.iter().find(|row| row.1.contains(&action)).unwrap();
    for (preset, action, keys, first) in [
        ("vim", "cut", "dd / x / ctrl-x", "dd"),
        ("vim", "trash", "D / delete", "D"),
        ("vim", "undo", "u / z / ctrl-z", "u"),
        ("default", "cut", "x / ctrl-x", "x"),
        ("default", "trash", "dd / delete", "dd"),
        ("default", "undo", "z / ctrl-z", "z"),
    ] {
        assert_eq!(spelling(&map, preset, row(action)), keys, "{preset} {action}");
        assert_eq!(hint(&map, preset, action), first, "{preset} {action}");
    }
}
