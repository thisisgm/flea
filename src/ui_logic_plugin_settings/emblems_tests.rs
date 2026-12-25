use super::*;
use crate::jsondoc::parse;

#[test]
fn xattr_parsing_handles_single_multi_case_duplicates_unknowns_and_cap() {
    assert_eq!(parse_xattr(b""), [None, None]);
    assert_eq!(parse_xattr(b"unknown,bogus"), [None, None]);
    assert_eq!(parse_xattr(b"synced"), [Some(Emblem::Synced), None]);
    assert_eq!(
        parse_xattr(b"  Syncing , SHARED , synced "),
        [Some(Emblem::Syncing), Some(Emblem::Shared)]
    );
    assert_eq!(
        parse_xattr(b"conflict,conflict,locked"),
        [Some(Emblem::Conflict), Some(Emblem::Locked)]
    );
    assert_eq!(parse_xattr(b"partial\n"), [Some(Emblem::Partial), None]);
    assert_eq!(
        parse_xattr(b"excluded,error"),
        [Some(Emblem::Excluded), Some(Emblem::Error)]
    );
}

#[test]
fn request_and_response_validation_enforce_bounds() {
    assert!(validate_request(&parse(r#"{"op":"emblems","paths":["/a","/b"]}"#).unwrap()).is_ok());
    assert!(validate_request(&parse(r#"{"op":"emblems","paths":[]}"#).unwrap()).is_err());
    assert!(validate_request(&parse(r#"{"op":"emblems","paths":["relative"]}"#).unwrap()).is_err());

    let too_many: Vec<String> = (0..=MAX_PATHS).map(|i| format!("\"/f{i}\"")).collect();
    let over_req = parse(&format!(
        r#"{{"op":"emblems","paths":[{}]}}"#,
        too_many.join(",")
    ))
    .unwrap();
    assert!(validate_request(&over_req).is_err());

    let valid_resp = parse(
        r#"{"op":"emblems","emblems":{"/a":["synced","shared","error"],"/b":["unknown"],"/c":[]}}"#,
    )
    .unwrap();
    assert!(validate_response(&valid_resp).is_ok());
    assert!(validate_response(&parse(r#"{"op":"emblems","emblems":[]}"#).unwrap()).is_err());
    assert!(
        validate_response(&parse(r#"{"op":"emblems","emblems":{"rel":["synced"]}}"#).unwrap())
            .is_err()
    );
    assert!(
        validate_response(&parse(r#"{"op":"emblems","emblems":{"/a":"synced"}}"#).unwrap())
            .is_err()
    );
}

#[test]
fn sanitize_ignores_non_viewport_unknowns_and_caps_to_two() {
    let response = parse(
        r#"{"op":"emblems","emblems":{
            "/view/a":["unknown","synced","synced","shared","error"],
            "/view/b":[],
            "/outside/secret":["locked"]
        }}"#,
    )
    .unwrap();
    let viewport = HashSet::from(["/view/a".to_owned(), "/view/b".to_owned()]);
    let got = sanitize_response(&response, &viewport);
    assert_eq!(got.len(), 2);
    assert_eq!(
        got.get("/view/a"),
        Some(&[Some(Emblem::Synced), Some(Emblem::Shared)])
    );
    assert_eq!(got.get("/view/b"), Some(&[None, None]));
    assert!(!got.contains_key("/outside/secret"));
}

#[test]
fn precedence_prefers_earlier_plugin_over_xattr_and_falls_back_when_omitted() {
    let mut first = HashMap::new();
    first.insert("/a".into(), [Some(Emblem::Conflict), Some(Emblem::Shared)]);
    first.insert("/cleared".into(), [None, None]);
    let mut second = HashMap::new();
    second.insert("/a".into(), [Some(Emblem::Synced), None]);
    second.insert("/b".into(), [Some(Emblem::Syncing), None]);
    let xattr = [Some(Emblem::Locked), Some(Emblem::Error)];

    assert_eq!(
        resolve("/a", [&first, &second], xattr, 2),
        [Some(Emblem::Conflict), Some(Emblem::Shared)]
    );
    assert_eq!(
        resolve("/a", [&first, &second], xattr, 1),
        [Some(Emblem::Conflict), None]
    );
    assert_eq!(
        resolve("/cleared", [&first, &second], xattr, 2),
        [None, None]
    );
    assert_eq!(
        resolve("/b", [&first, &second], xattr, 2),
        [Some(Emblem::Syncing), None]
    );
    assert_eq!(
        resolve("/omitted", [&first, &second], xattr, 2),
        [Some(Emblem::Locked), Some(Emblem::Error)]
    );
    assert_eq!(
        resolve("/omitted", [&first, &second], xattr, 1),
        [Some(Emblem::Locked), None]
    );
}

#[test]
fn invalidation_accepts_full_and_path_scoped_notifications() {
    assert_eq!(
        validate_invalidation(&parse(r#"{"op":"invalidate"}"#).unwrap()),
        Ok(None)
    );
    assert_eq!(
        validate_invalidation(&parse(r#"{"op":"invalidate","paths":["/a","/b"]}"#).unwrap()),
        Ok(Some(vec!["/a".into(), "/b".into()]))
    );
    assert!(
        validate_invalidation(&parse(r#"{"op":"invalidate","paths":["rel"]}"#).unwrap()).is_err()
    );
    assert!(validate_invalidation(&parse(r#"{"op":"other"}"#).unwrap()).is_err());
}

#[test]
fn settings_helpers_read_corner_and_count_defaults_and_stored_values() {
    assert_eq!(
        EmblemCorner::stored(&parse("{}").unwrap()),
        EmblemCorner::BottomRight
    );
    assert_eq!(
        EmblemCorner::stored(&parse(r#"{"emblemCorner":"top-left"}"#).unwrap()),
        EmblemCorner::TopLeft
    );
    assert_eq!(
        EmblemCorner::stored(&parse(r#"{"emblemCorner":"center"}"#).unwrap()),
        EmblemCorner::BottomRight
    );
    assert_eq!(stored_max_count(&parse("{}").unwrap()), 2);
    assert_eq!(
        stored_max_count(&parse(r#"{"emblemMaxCount":1}"#).unwrap()),
        1
    );
    assert_eq!(
        stored_max_count(&parse(r#"{"emblemMaxCount":2}"#).unwrap()),
        2
    );
}

#[test]
fn uischema_accepts_valid_emblem_settings_and_rejects_invalid_values() {
    let defaults = crate::uischema::defaults();
    for valid in [
        r#"{"emblemCorner":"bottom-right"}"#,
        r#"{"emblemCorner":"bottom-left"}"#,
        r#"{"emblemCorner":"top-right"}"#,
        r#"{"emblemCorner":"top-left"}"#,
        r#"{"emblemMaxCount":1}"#,
        r#"{"emblemMaxCount":2}"#,
    ] {
        let patch = crate::jsondoc::parse(valid).unwrap();
        assert!(
            crate::uistate::patched(&defaults, &patch).is_ok(),
            "expected valid emblem patch {valid}"
        );
    }
    for invalid in [
        r#"{"emblemCorner":"center"}"#,
        r#"{"emblemCorner":1}"#,
        r#"{"emblemMaxCount":0}"#,
        r#"{"emblemMaxCount":3}"#,
        r#"{"emblemMaxCount":1.5}"#,
        r#"{"emblemMaxCount":"2"}"#,
    ] {
        let patch = crate::jsondoc::parse(invalid).unwrap();
        assert!(
            crate::uistate::patched(&defaults, &patch).is_err(),
            "expected invalid emblem patch {invalid} to be rejected"
        );
    }
}
