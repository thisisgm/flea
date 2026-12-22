use super::*;

#[test]
fn tab_walks_field_cancel_unlock_and_unlocking_holds_cancel_alone() {
    let mut card = opened();
    assert_eq!(card.tab_stops(), [Part::Field, Part::Eye, Part::Cancel]);
    typed(&mut card, "a");
    assert_eq!(
        card.tab_stops(),
        [Part::Field, Part::Eye, Part::Cancel, Part::Unlock]
    );
    for stop in [Part::Eye, Part::Cancel, Part::Unlock, Part::Field] {
        card.step_tab(false);
        assert_eq!(card.focus, Some(stop));
    }
    card.step_tab(true);
    assert_eq!(card.focus, Some(Part::Unlock));
    card.submit(0);
    assert_eq!(card.tab_stops(), [Part::Cancel]);
    card.type_text("ignored");
    assert!(card.field.is_empty(), "typing while unlocking is refused");
}
