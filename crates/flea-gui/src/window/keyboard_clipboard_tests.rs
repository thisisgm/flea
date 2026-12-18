use super::{keys, paste_input, Input};

#[test]
fn paste_input_accepts_text_shortcuts_without_accepting_other_modifiers() {
    let paste = |modifiers, key| {
        paste_input(Input {
            key,
            text: "",
            modifiers,
        })
    };
    assert!(paste(keys::CONTROL, "v"));
    assert!(paste(keys::CONTROL | keys::SHIFT, "V"));
    assert!(paste(keys::SUPER, "v"));
    assert!(paste(keys::SHIFT, "Insert"));
    assert!(!paste(keys::CONTROL | keys::ALT, "v"));
    assert!(!paste(keys::CONTROL | keys::SUPER, "v"));
    assert!(!paste(keys::SUPER | keys::SHIFT, "v"));
    assert!(!paste(keys::CONTROL | keys::SHIFT, "Insert"));
}
