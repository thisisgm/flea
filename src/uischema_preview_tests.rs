//! The preview group: split pane defaults, validation and persistence.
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
