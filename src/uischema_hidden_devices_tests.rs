//! Schema validation, healing, deduplication, and round-trip tests for `places.hiddenDevices`.
use super::*;
use crate::jsondoc::{self, Json};
use crate::uistate;

#[test]
fn hidden_devices_defaults_empty_and_missing_key_loads_cleanly() {
    let fresh = defaults();
    assert_eq!(
        fresh
            .get("places")
            .and_then(|p| p.get("hiddenDevices"))
            .and_then(Json::as_array)
            .map(<[Json]>::len),
        Some(0)
    );
    let legacy = uistate::from_file(r#"{"places":{"showUnmounted":true}}"#);
    assert_eq!(
        legacy
            .get("places")
            .and_then(|p| p.get("hiddenDevices"))
            .and_then(Json::as_array)
            .map(<[Json]>::len),
        Some(0)
    );
}

#[test]
fn hidden_devices_round_trips_and_heals_malformed_or_duplicate_entries() {
    let raw = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"partuuid:1111-2222","label":"WorkSSD"},"#,
        r#"{"id":"partuuid:1111-2222","label":"Duplicate"},"#,
        r#"{"id":"","label":"EmptyId"},"#,
        r#"{"id":"bad\nid","label":"CtrlId"},"#,
        r#"{"id":"uuid:3333","label":"Bad\u0007Label"},"#,
        r#"42,"#,
        r#"{"id":"device:/dev/sdb1","label":"Backup"}"#,
        r#"]}}"#,
    );
    let loaded = uistate::from_file(raw);
    let rendered = jsondoc::render(&loaded);
    let reloaded = uistate::from_file(&rendered);
    let entries = reloaded
        .get("places")
        .and_then(|p| p.get("hiddenDevices"))
        .and_then(Json::as_array)
        .expect("hiddenDevices array");
    assert_eq!(entries.len(), 2);
    assert_eq!(
        entries[0].get("id").and_then(Json::as_str),
        Some("partuuid:1111-2222")
    );
    assert_eq!(
        entries[0].get("label").and_then(Json::as_str),
        Some("WorkSSD")
    );
    assert_eq!(
        entries[1].get("id").and_then(Json::as_str),
        Some("device:/dev/sdb1")
    );
    assert_eq!(
        entries[1].get("label").and_then(Json::as_str),
        Some("Backup")
    );
}

#[test]
fn hidden_devices_caps_at_64_and_rejects_malformed_patches() {
    let many: Vec<String> = (0..70)
        .map(|i| format!(r#"{{"id":"partuuid:id-{i}","label":"Drive {i}"}}"#))
        .collect();
    let doc = format!(r#"{{"places":{{"hiddenDevices":[{}]}}}}"#, many.join(","));
    let loaded = uistate::from_file(&doc);
    let kept = loaded
        .get("places")
        .and_then(|p| p.get("hiddenDevices"))
        .and_then(Json::as_array)
        .expect("array");
    assert_eq!(kept.len(), 64);

    let current = uistate::from_file("{}");
    let over_cap = jsondoc::parse(&doc).unwrap();
    assert!(uistate::patched(&current, &over_cap).is_err());

    let long_id = "x".repeat(257);
    let long_label = "y".repeat(129);
    for bad in [
        r#"{"places":{"hiddenDevices":"nope"}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"","label":"A"}]}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"partuuid:","label":"A"}]}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"uuid:","label":"A"}]}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"device:","label":"A"}]}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"partuuid:   ","label":"A"}]}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":{"partuuid:":"A"}}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":{"uuid:":null}}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":{"device:":"A"}}}"#.to_owned(),
        r#"{"places":{"hiddenDevices":[{"id":"a\tb","label":"A"}]}}"#.to_owned(),
        format!(r#"{{"places":{{"hiddenDevices":[{{"id":"{long_id}","label":"A"}}]}}}}"#),
        format!(
            r#"{{"places":{{"hiddenDevices":[{{"id":"device:/dev/sda1","label":"{long_label}"}}]}}}}"#
        ),
    ] {
        let patch = jsondoc::parse(&bad).unwrap();
        assert!(
            uistate::patched(&current, &patch).is_err(),
            "patch must be rejected: {bad}"
        );
    }
}

fn read_hidden_ids(doc: &Json) -> Vec<(String, String)> {
    doc.get("places")
        .and_then(|p| p.get("hiddenDevices"))
        .and_then(Json::as_array)
        .unwrap_or(&[])
        .iter()
        .map(|item| {
            (
                item.get("id")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_owned(),
                item.get("label")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_owned(),
            )
        })
        .collect()
}

fn delta_hide(id: &str, label: &str) -> Json {
    Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![(
            "hiddenDevices".into(),
            Json::Obj(vec![(id.into(), Json::Str(label.into()))]),
        )]),
    )])
}

fn delta_show(id: &str) -> Json {
    Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![(
            "hiddenDevices".into(),
            Json::Obj(vec![(id.into(), Json::Null)]),
        )]),
    )])
}

#[test]
fn hidden_devices_heals_empty_prefixed_ids_and_deduplicates_uuid_case_variants() {
    let raw = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"partuuid:","label":"EmptyPart"},"#,
        r#"{"id":"uuid:   ","label":"EmptyUuid"},"#,
        r#"{"id":"device:","label":"EmptyDev"},"#,
        r#"{"id":"partuuid:AAAA-1111","label":"DriveOne"},"#,
        r#"{"id":"partuuid:aaaa-1111","label":"DriveOneDup"},"#,
        r#"{"id":"uuid:BBBB-2222","label":"DriveTwo"},"#,
        r#"{"id":"uuid:bbbb-2222","label":"DriveTwoDup"}"#,
        r#"]}}"#,
    );
    let loaded = uistate::from_file(raw);
    let items = read_hidden_ids(&loaded);
    assert_eq!(
        items,
        vec![
            ("partuuid:aaaa-1111".into(), "DriveOne".into()),
            ("uuid:bbbb-2222".into(), "DriveTwo".into()),
        ]
    );

    // One Show removes the case-normalized record cleanly.
    let after = uistate::patched(&loaded, &delta_show("partuuid:AAAA-1111")).unwrap();
    assert_eq!(
        read_hidden_ids(&after),
        vec![("uuid:bbbb-2222".into(), "DriveTwo".into())]
    );
}

#[test]
fn concurrent_two_window_hide_and_show_preserve_both_operations_and_cap() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "flea-hidden-concurrency-{}-{stamp}",
        std::process::id()
    ));
    let state_dir = root.join("state");
    let config_dir = root.join("config");
    std::fs::create_dir_all(&state_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    let store = crate::uistore::Store::at(&state_dir, &config_dir);

    // Derive Hide A and Hide B from the same empty snapshot, apply A then B -> both survive.
    let _empty = store.read();
    let hide_a = delta_hide("partuuid:aaaa", "DriveA");
    let hide_b = delta_hide("partuuid:bbbb", "DriveB");
    store.update_preferences(&hide_a).unwrap();
    store.update_preferences(&hide_b).unwrap();
    let reopened = store.read();
    let ids: Vec<String> = read_hidden_ids(&reopened)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    assert_eq!(ids, vec!["partuuid:aaaa", "partuuid:bbbb"]);

    // Derive Show A and Show B from the same [A, B] snapshot, apply A then B -> [].
    let show_a = delta_show("partuuid:aaaa");
    let show_b = delta_show("partuuid:bbbb");
    store.update_preferences(&show_a).unwrap();
    store.update_preferences(&show_b).unwrap();
    assert!(read_hidden_ids(&store.read()).is_empty());

    // Cap enforcement under concurrent writes: 63 existing + two concurrent hides -> 64 kept, no displacement.
    let seed_entries: Vec<Json> = (0..63)
        .map(|i| {
            Json::Obj(vec![
                ("id".into(), Json::Str(format!("partuuid:seed-{i:02}"))),
                ("label".into(), Json::Str(format!("Seed {i}"))),
            ])
        })
        .collect();
    let seed_patch = Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![("hiddenDevices".into(), Json::Arr(seed_entries))]),
    )]);
    store.update_preferences(&seed_patch).unwrap();
    let hide_64 = delta_hide("partuuid:item-64", "Drive64");
    let hide_65 = delta_hide("partuuid:item-65", "Drive65");
    store.update_preferences(&hide_64).unwrap();
    store.update_preferences(&hide_65).unwrap();
    let final_list = read_hidden_ids(&store.read());
    assert_eq!(final_list.len(), 64);
    assert_eq!(final_list[0].0, "partuuid:seed-00");
    assert_eq!(final_list[63].0, "partuuid:item-64");

    let _ = std::fs::remove_dir_all(&root);
}
