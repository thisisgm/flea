//! A spelled chord names its cap and modifier set, so two spellings of one press compare equal on any layout.
use super::*;
use crate::keys::physical::Sample;

fn board() -> SheetKeyboard {
    let key = |us: &str, shifted: &str| Sample {
        key: us.into(),
        us: Some(us.into()),
        text: Some(us.into()),
        shifted: Some(shifted.into()),
    };
    let samples = [key("g", "G"), key(",", "<"), key(".", ">"), key("/", "?")];
    SheetKeyboard::new(&samples, |_, _| None)
}

#[test]
fn two_spellings_of_one_press_name_one_cell_and_a_letter_keeps_its_case() {
    let board = board();
    let words = board.cap_words();
    let cells = |keys: &str| board.cells(&words, &spell(keys));
    let at = |us: &str| {
        let mut faces = board.faces.iter();
        faces.position(|face| face.cap.us == us).expect("a cap")
    };
    // Named punctuation and its symbol.
    assert_eq!(cells("ctrl-comma"), [(at(","), CONTROL)]);
    assert_eq!(cells("ctrl-,"), cells("ctrl-comma"));
    // A symbol typed with Shift is the key under it with Shift, however the chord says so.
    assert_eq!(cells("?"), [(at("/"), SHIFT)]);
    assert_eq!(cells("shift-/"), cells("?"));
    assert_eq!(cells("ctrl-shift-."), [(at("."), CONTROL | SHIFT)]);
    assert_eq!(cells("ctrl-shift-greater"), cells("ctrl-shift-."));
    // A letter and its capital are two keys, and a capital is its Shift chord.
    assert_eq!(cells("g"), [(at("g"), 0)]);
    assert_eq!(cells("G"), [(at("g"), SHIFT)]);
    assert_eq!(cells("shift-g"), cells("G"));
    // A sequence of keys, a word no cap reads and a held word that is no modifier name no cell.
    assert!(cells("gg").is_empty());
    assert!(cells("f13").is_empty());
    assert!(board.cells(&words, "HYPER + G").is_empty());
}

#[test]
fn the_key_table_spells_two_modifiers_as_one_word_and_the_caps_read_both() {
    assert_eq!(spell("supershift-z"), "SHIFT + SUPER + Z");
    assert_eq!(spell("supershift-period"), spell("super-shift-."));
    assert_eq!(spell("superalt-v"), spell("super-alt-v"));
    // A row that only starts like one stays a plain word.
    assert_eq!(spell("supershift"), "S U P E R S H I F T");
}
