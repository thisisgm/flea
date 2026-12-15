// Another window's write keeps this window's own per-window keys and leaves, and takes the shared ones.
use super::keep_own;
use flea::jsondoc::{parse, Json};

fn at<'a>(doc: &'a Json, path: &[&str]) -> Option<&'a Json> {
    path.iter().try_fold(doc, |node, key| node.get(key))
}

#[test]
fn a_reread_keeps_every_window_key_and_leaf_this_window_holds() {
    let own = parse(
        r#"{"view":"grid","sort":{"key":"size"},"columnWidths":{"size":90},
        "places":{"rail":"hidden","showHome":true},
        "preview":{"list":true,"column":false,"thumbSize":"large"},"hidden":false}"#,
    )
    .unwrap();
    let mut document = parse(
        r#"{"view":"list","sort":{"key":"name"},"columnWidths":{"size":40},
        "places":{"rail":"shown","showHome":false},
        "preview":{"list":false,"column":true,"thumbSize":"small","ctrlZoom":false},"hidden":true}"#,
    )
    .unwrap();
    keep_own(&mut document, &own, std::iter::empty());
    let word = |path: &[&str]| {
        at(&document, path)
            .and_then(Json::as_str)
            .map(str::to_owned)
    };
    let flag = |path: &[&str]| at(&document, path).and_then(Json::as_bool);
    assert_eq!(word(&["view"]).as_deref(), Some("grid"));
    assert_eq!(word(&["sort", "key"]).as_deref(), Some("size"));
    assert_eq!(
        at(&document, &["columnWidths", "size"]).and_then(Json::as_f64),
        Some(90.)
    );
    assert_eq!(word(&["places", "rail"]).as_deref(), Some("hidden"));
    assert_eq!(word(&["preview", "thumbSize"]).as_deref(), Some("large"));
    assert_eq!(
        (flag(&["preview", "list"]), flag(&["preview", "column"])),
        (Some(true), Some(false))
    );
    // Shared keys and leaves take the other window's write.
    assert_eq!(flag(&["places", "showHome"]), Some(false));
    assert_eq!(flag(&["preview", "ctrlZoom"]), Some(false));
    assert_eq!(flag(&["hidden"]), Some(true));
}

#[test]
fn a_held_leaf_restores_into_a_group_the_reread_omits() {
    let own = parse(r#"{"places":{"rail":"hidden"},"preview":{"thumbSize":"large"}}"#).unwrap();
    let mut document = parse(r#"{"hidden":true}"#).unwrap();
    keep_own(&mut document, &own, std::iter::empty());
    assert_eq!(
        at(&document, &["places", "rail"]).and_then(Json::as_str),
        Some("hidden")
    );
    assert_eq!(
        at(&document, &["preview", "thumbSize"]).and_then(Json::as_str),
        Some("large")
    );
    assert_eq!(
        at(&document, &["hidden"]).and_then(Json::as_bool),
        Some(true),
        "the rest of the reread stays"
    );
}

#[test]
fn a_window_key_this_window_never_held_is_not_taken_from_the_file() {
    let own = parse(r#"{"places":{"showHome":true}}"#).unwrap();
    let mut document = parse(r#"{"dual":{"right":"/x"},"places":{"rail":"hidden"}}"#).unwrap();
    let owed = parse(r#"{"view":"columns"}"#).unwrap();
    keep_own(&mut document, &own, std::iter::once(&owed));
    let right = at(&document, &["dual", "right"]).and_then(Json::as_str);
    assert_ne!(right, Some("/x"), "the file's dual pane is not taken");
    let rail = at(&document, &["places", "rail"]).and_then(Json::as_str);
    assert_ne!(rail, Some("hidden"), "the file's rail is not taken");
    assert_eq!(
        document.get("view").and_then(Json::as_str),
        Some("columns"),
        "an owed patch still lands"
    );
}

#[test]
fn keep_own_replaces_non_object_group_and_groups_multiple_missing_leaves() {
    let own = parse(r#"{"preview":{"column":true,"thumbSize":"large"}}"#).unwrap();
    let mut non_obj = parse(r#"{"preview":null,"hidden":true}"#).unwrap();
    keep_own(&mut non_obj, &own, std::iter::empty());
    assert_eq!(
        at(&non_obj, &["preview", "thumbSize"]).and_then(Json::as_str),
        Some("large"),
        "a non-object group is replaced when restoring held leaves"
    );
    assert_eq!(
        at(&non_obj, &["preview", "column"]).and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        at(&non_obj, &["hidden"]).and_then(Json::as_bool),
        Some(true),
        "sibling reread keys stay intact alongside a replaced group"
    );

    let mut missing = parse(r#"{"hidden":true}"#).unwrap();
    keep_own(&mut missing, &own, std::iter::empty());
    assert_eq!(
        at(&missing, &["preview", "column"]).and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        at(&missing, &["preview", "thumbSize"]).and_then(Json::as_str),
        Some("large")
    );
    assert_eq!(
        at(&missing, &["hidden"]).and_then(Json::as_bool),
        Some(true),
        "sibling reread keys stay intact alongside a created group"
    );
    let preview_keys = match &missing {
        Json::Obj(pairs) => pairs.iter().filter(|(k, _)| k == "preview").count(),
        other => panic!("expected root object, got {other:?}"),
    };
    assert_eq!(
        preview_keys, 1,
        "multiple leaves in a newly created group must not duplicate the group key"
    );
}
