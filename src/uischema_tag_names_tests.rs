use super::*;
#[test]
fn split_preview_defaults_and_validates_its_shared_width() {
    let defaults = defaults();
    let preview = defaults.get("preview").unwrap();
    assert_eq!(preview.get("list").and_then(Json::as_bool), Some(false));
    assert_eq!(preview.get("listWidth").and_then(Json::as_f64), Some(0.));

    assert_eq!(preview.get("grid").and_then(Json::as_bool), Some(false));

    let patch =
        crate::jsondoc::parse(r#"{"preview":{"grid":true,"listWidth":100,"width":42}}"#).unwrap();
    let updated = crate::uistate::patched(&defaults, &patch).unwrap();
    let preview = updated.get("preview").unwrap();
    assert_eq!(preview.get("list").and_then(Json::as_bool), Some(false));
    assert_eq!(preview.get("grid").and_then(Json::as_bool), Some(true));
    assert_eq!(preview.get("listWidth").and_then(Json::as_f64), Some(100.));
    assert_eq!(preview.get("width").and_then(Json::as_f64), Some(42.));
    assert_eq!(
        crate::uistate::from_file(&crate::jsondoc::render(&updated)),
        updated
    );
    let invalid = crate::jsondoc::parse(r#"{"preview":{"grid":"true"}}"#).unwrap();
    assert!(crate::uistate::patched(&defaults, &invalid).is_err());
    for value in ["-1", "101", "1.5", "true"] {
        let patch =
            crate::jsondoc::parse(&format!(r#"{{"preview":{{"listWidth":{value}}}}}"#)).unwrap();
        assert!(
            crate::uistate::patched(&defaults, &patch).is_err(),
            "{value}"
        );
    }
}

#[test]
fn tag_names_defaults_validates_merges_resets_and_heals() {
    let d = defaults();
    assert_eq!(d.get("tagNames"), Some(&Json::Obj(Vec::new())));

    let patch =
        jsondoc::parse(r#"{"tagNames":{"red":"  Urgent  ","blue":"Client Work"}}"#).unwrap();
    let updated = crate::uistate::patched(&d, &patch).unwrap();
    let map = updated.get("tagNames").unwrap();
    assert_eq!(map.get("red").and_then(Json::as_str), Some("Urgent"));
    assert_eq!(map.get("blue").and_then(Json::as_str), Some("Client Work"));
    assert_eq!(map.as_object().map(<[(String, Json)]>::len), Some(2));

    // Patching another slot keeps existing slots.
    let second = jsondoc::parse(r#"{"tagNames":{"green":"Done"}}"#).unwrap();
    let updated = crate::uistate::patched(&updated, &second).unwrap();
    let map = updated.get("tagNames").unwrap();
    assert_eq!(map.get("red").and_then(Json::as_str), Some("Urgent"));
    assert_eq!(map.get("green").and_then(Json::as_str), Some("Done"));
    assert_eq!(map.get("blue").and_then(Json::as_str), Some("Client Work"));

    // Empty string or null clears the slot back to default.
    let reset = jsondoc::parse(r#"{"tagNames":{"red":"","blue":null}}"#).unwrap();
    let updated = crate::uistate::patched(&updated, &reset).unwrap();
    let map = updated.get("tagNames").unwrap();
    assert_eq!(map.get("red"), None);
    assert_eq!(map.get("blue"), None);
    assert_eq!(map.get("green").and_then(Json::as_str), Some("Done"));

    // Invalid patches (including BiDi/invisible chars, duplicates, and other colour names) are rejected cleanly.
    let long_name = "a".repeat(MAX_TAG_NAME_CHARS + 1);
    for bad in [
        r#"{"tagNames":"red"}"#.to_string(),
        r#"{"tagNames":{"magenta":"Nope"}}"#.to_string(),
        r#"{"tagNames":{"Red":"WrongCase"}}"#.to_string(),
        r#"{"tagNames":{"red":42}}"#.to_string(),
        r#"{"tagNames":{"red":"Line1\nLine2"}}"#.to_string(),
        r#"{"tagNames":{"red":"\u202eSpoof"}}"#.to_string(),
        r#"{"tagNames":{"red":"\u200b\u2060"}}"#.to_string(),
        r#"{"tagNames":{"red":"Blue"}}"#.to_string(),
        r#"{"tagNames":{"red":"Work","blue":"work"}}"#.to_string(),
        format!(r#"{{"tagNames":{{"red":"{long_name}"}}}}"#),
    ] {
        let patch = jsondoc::parse(&bad).unwrap();
        assert!(crate::uistate::patched(&d, &patch).is_err(), "{bad}");
    }

    // Duplicate across sequential patches is rejected, while moving a name in one patch succeeds.
    let dup = jsondoc::parse(r#"{"tagNames":{"blue":"done"}}"#).unwrap();
    assert!(crate::uistate::patched(&updated, &dup).is_err());
    let move_name = jsondoc::parse(r#"{"tagNames":{"green":"","blue":"Done"}}"#).unwrap();
    let moved = crate::uistate::patched(&updated, &move_name).unwrap();
    assert_eq!(moved.get("tagNames").unwrap().get("green"), None);
    assert_eq!(
        moved.get("tagNames").unwrap().get("blue").and_then(Json::as_str),
        Some("Done")
    );

    // Hand-edited ui.json heals bad, invisible-only, duplicate, and colliding entries individually.
    let healed = crate::uistate::from_file(
        r#"{"tagNames":{"red":"  Priority  ","magenta":"Drop","orange":"\u202eBad","yellow":"\u200b\u2060","green":"Blue","blue":"priority","gray":"Archive"}}"#,
    );
    let map = healed.get("tagNames").unwrap();
    assert_eq!(map.get("red").and_then(Json::as_str), Some("Priority"));
    assert_eq!(map.get("gray").and_then(Json::as_str), Some("Archive"));
    assert_eq!(map.get("orange").and_then(Json::as_str), Some("Bad"));
    assert_eq!(map.get("magenta"), None);
    assert_eq!(map.get("yellow"), None);
    assert_eq!(map.get("green"), None);
    assert_eq!(map.get("blue"), None);
}
