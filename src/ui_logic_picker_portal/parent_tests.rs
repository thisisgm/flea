// The caller's window as tools/flea-portal hands it over, and every shape that must leave the picker a plain window.
use super::request;

fn parent(value: &str) -> Option<String> {
    let text = format!(
        r#"{{"parent_window":{}}}"#,
        crate::jsondoc::render(&crate::jsondoc::Json::Str(value.into()))
    );
    request(&text).parent
}

#[test]
fn a_wayland_parent_is_read_as_its_bare_handle() {
    assert_eq!(
        parent("wayland:0f1c6c0a-6a0e-4b57-9d0e-3f5b8c1d2e4f").as_deref(),
        Some("0f1c6c0a-6a0e-4b57-9d0e-3f5b8c1d2e4f")
    );
    let longest = "h".repeat(256);
    assert_eq!(
        parent(&format!("wayland:{longest}")).as_deref(),
        Some(longest.as_str())
    );
}

#[test]
fn a_malformed_or_foreign_parent_is_no_parent() {
    let too_long = format!("wayland:{}", "h".repeat(257));
    for value in [
        "",
        "wayland",
        "wayland:",
        "x11:2a00007",
        "WAYLAND:abc",
        " wayland:abc",
        "wayland:a b",
        "wayland:a\0b",
        "wayland:a\n",
        "wayland:a\u{7f}",
        "wayland:\u{e9}",
        too_long.as_str(),
    ] {
        assert_eq!(parent(value), None, "{value:?}");
    }
    for text in [
        "{}",
        r#"{"parent_window":7}"#,
        r#"{"parent_window":["wayland:a"]}"#,
    ] {
        assert_eq!(request(text).parent, None, "{text}");
    }
}

#[test]
fn modal_is_only_ever_a_true_boolean() {
    assert!(request(r#"{"modal":true}"#).modal);
    for text in [
        "{}",
        r#"{"modal":false}"#,
        r#"{"modal":"true"}"#,
        r#"{"modal":1}"#,
    ] {
        assert!(!request(text).modal, "{text}");
    }
}
