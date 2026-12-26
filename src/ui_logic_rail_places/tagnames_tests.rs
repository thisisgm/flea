use super::tagnames::*;
use crate::jsondoc::parse;

use super::testing::english;

#[test]
fn sanitize_strips_controls_bidi_invisible_trims_and_bounds_characters() {
    assert_eq!(sanitize_name("  Urgent\n\t "), "Urgent");
    assert_eq!(sanitize_name("\x00\x1f  "), "");
    assert_eq!(sanitize_name("\u{200B}\u{2060}\u{FEFF}\u{061C}  "), "");
    assert_eq!(sanitize_name("\u{202E}Urgent\u{202C}\u{2066}A\u{2069}"), "UrgentA");
    let over = format!("{} extra", "x".repeat(MAX_NAME_CHARS));
    assert_eq!(sanitize_name(&over).chars().count(), MAX_NAME_CHARS);
}

#[test]
fn custom_names_and_display_fall_back_to_localized_colour_and_keep_foreign() {
    let catalog = english();
    let doc =
        parse(r#"{"tagNames":{"red":"Urgent","blue":"Client A","unknown":"Ignored"}}"#).unwrap();
    let custom = custom_names(&doc);
    assert_eq!(display_name(&catalog, &custom, "Red"), "Urgent");
    assert_eq!(display_name(&catalog, &custom, "red"), "Urgent");
    assert_eq!(display_name(&catalog, &custom, "Blue"), "Client A");
    assert_eq!(display_name(&catalog, &custom, "Green"), "Green");
    assert_eq!(display_name(&catalog, &custom, "ForeignTag"), "ForeignTag");
}

#[test]
fn search_query_resolves_custom_quoted_and_leaves_canonical_unchanged() {
    let catalog = english();
    let doc = parse(r#"{"tagNames":{"red":"Urgent","blue":"Client Work"}}"#).unwrap();
    let custom = custom_names(&doc);
    assert_eq!(
        resolve_search_query("tag:Urgent notes", &custom, &catalog),
        "tag:Red notes"
    );
    assert_eq!(
        resolve_search_query(r#"tag:"Client Work" pdf"#, &custom, &catalog),
        "tag:Blue pdf"
    );
    assert_eq!(
        resolve_search_query("tag:red", &custom, &catalog),
        "tag:red"
    );
    assert_eq!(
        resolve_search_query("tag:Red", &custom, &catalog),
        "tag:Red"
    );
    assert_eq!(
        resolve_search_query("tag:CustomForeign", &custom, &catalog),
        "tag:CustomForeign"
    );
}

#[test]
fn canonical_names_win_over_custom_names_even_when_colliding_or_swapped() {
    let catalog = english();
    let mut red_as_blue: CustomNames = Default::default();
    red_as_blue[0] = Some("Blue".into());
    assert_eq!(match_term("Blue", &red_as_blue, &catalog), Some(4));
    assert_eq!(match_term("blue", &red_as_blue, &catalog), Some(4));
    assert_eq!(resolve_search_query("tag:Blue", &red_as_blue, &catalog), "tag:Blue");
    assert_eq!(
        search_tag_chip("tag:Blue", &red_as_blue, &catalog),
        Some(SearchTagChip {
            slot: 4,
            label: "Blue".into(),
            rest: String::new(),
        })
    );

    let mut swapped: CustomNames = Default::default();
    swapped[0] = Some("Blue".into());
    swapped[4] = Some("Red".into());
    assert_eq!(match_term("Red", &swapped, &catalog), Some(0));
    assert_eq!(match_term("Blue", &swapped, &catalog), Some(4));
    assert_eq!(resolve_search_query("tag:Red", &swapped, &catalog), "tag:Red");
    assert_eq!(resolve_search_query("tag:Blue", &swapped, &catalog), "tag:Blue");
    assert_eq!(
        search_tag_chip("tag:Red", &swapped, &catalog),
        Some(SearchTagChip {
            slot: 0,
            label: "Blue".into(),
            rest: String::new(),
        })
    );
    assert_eq!(
        search_tag_chip("tag:Blue", &swapped, &catalog),
        Some(SearchTagChip {
            slot: 4,
            label: "Red".into(),
            rest: String::new(),
        })
    );
}

#[test]
fn name_conflicts_catches_duplicates_and_other_slot_canonical_names() {
    let catalog = english();
    let doc = parse(r#"{"tagNames":{"red":"Urgent"}}"#).unwrap();
    let custom = custom_names(&doc);
    assert!(name_conflicts(4, "urgent", &custom, &catalog));
    assert!(name_conflicts(4, "Urgent", &custom, &catalog));
    assert!(!name_conflicts(0, "urgent", &custom, &catalog));
    assert!(name_conflicts(0, "Blue", &custom, &catalog));
    assert!(name_conflicts(0, "blue", &custom, &catalog));
    assert!(!name_conflicts(0, "Red", &custom, &catalog));
    assert!(!name_conflicts(4, "Client Work", &custom, &catalog));
    assert!(!name_conflicts(4, "", &custom, &catalog));
}

#[test]
fn search_tag_chip_shows_custom_label_for_canonical_or_custom_query() {
    let catalog = english();
    let doc = parse(r#"{"tagNames":{"red":"Urgent","blue":"Client Work"}}"#).unwrap();
    let custom = custom_names(&doc);
    assert_eq!(
        search_tag_chip("tag:Red invoice", &custom, &catalog),
        Some(SearchTagChip {
            slot: 0,
            label: "Urgent".into(),
            rest: "invoice".into()
        })
    );
    assert_eq!(
        search_tag_chip(r#"tag:"Client Work""#, &custom, &catalog),
        Some(SearchTagChip {
            slot: 4,
            label: "Client Work".into(),
            rest: String::new()
        })
    );
    assert_eq!(search_tag_chip("plain query", &custom, &catalog), None);
}
