use super::super::errors;
use super::*;

fn window(message: &str, catalog: &I18n) -> Option<String> {
    said(message, catalog, |cause| {
        errors::sentence("rename", cause, "20").render(catalog)
    })
}

#[test]
fn the_sentence_says_what_is_back_and_that_undo_can_be_tried_again() {
    let en = crate::ui_logic_status_feedback::tests::english();
    let part = join("already exists.", 1019, 1040);
    assert_eq!(part, "already exists; restored 1019 of 1040 items; Undo can be tried again");
    let cause = errors::sentence("rename", "already exists", "20").render(&en);
    assert_eq!(
        window(&part, &en).unwrap(),
        format!("{cause} Restored 1,019 of 1,040 items · Undo can be tried again.")
    );
    // Inside another sentence, without the closing stop.
    assert!(errors::clause(&part, &en).ends_with("Restored 1,019 of 1,040 items · Undo can be tried again"));
    let none = join("already exists", 0, 40);
    assert_eq!(none, "already exists; Undo can be tried again");
    assert_eq!(window(&none, &en).unwrap(), format!("{cause} Undo can be tried again."));
    assert_eq!(window("already exists", &en), None);
}
