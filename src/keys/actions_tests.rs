use super::*;

#[test]
fn builtin_ids_come_from_the_key_table_without_arms_or_repeats() {
    let ids = builtin_ids();
    for id in [
        "copy",
        "paste",
        "trash",
        "viewGrid",
        "windowNew",
        "tab1",
        "newFolder",
    ] {
        assert!(ids.contains(&id), "{id} is a key action");
    }
    assert!(!SEQUENCES.is_empty());
    for pair in SEQUENCES {
        assert!(
            !ids.contains(&pair.arm),
            "{} is a pair arm, never an id",
            pair.arm
        );
        assert_eq!(parse(pair.arm), None);
    }
    assert!(!ids.contains(&""));
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, ids, "sorted and distinct");
    assert!(
        ids.iter().all(|id| !id.contains(':')),
        "a colon marks plugin ids only"
    );
}

#[test]
fn ids_resolve_to_their_kind_and_unknown_words_do_not() {
    assert_eq!(parse("viewGrid"), Some(Id::Builtin("viewGrid")));
    assert_eq!(
        parse("example.checksums:sha256"),
        Some(Id::Plugin {
            plugin: "example.checksums",
            action: "sha256"
        })
    );
    for unknown in [
        "",
        "noSuchAction",
        "copyArm",
        ":sha256",
        "example.checksums:",
        "a:b:c",
        "a b:c",
        "a/b:c",
    ] {
        assert_eq!(parse(unknown), None, "{unknown:?}");
    }
}

#[test]
fn availability_follows_the_key_context() {
    assert!(available_in("viewGrid", Context::Listing));
    assert!(
        !available_in("viewGrid", Context::Menu),
        "a listing key does nothing while a menu holds the keys"
    );
    assert!(
        available_in("copy", Context::Listing),
        "a paired action runs where its key does"
    );
    assert!(available_in("tab1", Context::Listing));
    assert!(!available_in("tab1", Context::Preview));
    assert!(available_in("newFolder", Context::Listing));
    assert!(!available_in("noSuchAction", Context::Listing));
}

#[test]
fn every_unbound_action_is_bindable_categorized_and_labeled() {
    use crate::keys::{user, PRESETS, SHEET_GROUPS, UNBOUND_ACTIONS};
    use crate::ui_logic_settings_pages::sheet_keyboard::group_of;

    assert!(UNBOUND_ACTIONS.len() >= 50);
    let ids = builtin_ids();
    let en = crate::jsondoc::parse(include_str!("../../i18n/en/flea.json")).expect("en catalog");
    for row in UNBOUND_ACTIONS {
        assert!(
            ids.contains(&row.action),
            "missing builtin id {}",
            row.action
        );
        assert_eq!(parse(row.action), Some(Id::Builtin(row.action)));
        assert!(
            available_in(row.action, Context::Listing),
            "{} must be available in listing",
            row.action
        );
        assert_eq!(
            user::builtin_label(row.action),
            Some(row.label_key),
            "label key for {}",
            row.action
        );
        assert!(
            en.get(row.label_key).is_some(),
            "missing English catalog key {} for {}",
            row.label_key,
            row.action
        );
        let group = group_of(row.action).expect("categorized in SHEET_GROUPS");
        assert_eq!(SHEET_GROUPS[group].id, row.group, "{}", row.action);
        for preset in PRESETS {
            assert!(
                !crate::keys::binding_rows(preset, Frontend::Gui)
                    .any(|bound| bound.action == row.action),
                "{} must stay unbound in preset {preset}",
                row.action
            );
        }
    }
}
