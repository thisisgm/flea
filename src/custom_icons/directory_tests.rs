use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn desktop_sections_and_unrelated_bytes_survive_edit_and_reset() {
    let body = "# header\r\n[Desktop Entry]\r\nName=Work\r\nIcon=old\r\nIcon=duplicate\r\n[Other]\r\nIcon=keep";
    let updated = edit_body(body, Some("folder-code"));
    assert_eq!(directory_value(&updated), Some("folder-code"));
    assert_eq!(
        edit_body(&updated, None),
        "# header\r\n[Desktop Entry]\r\nName=Work\r\n[Other]\r\nIcon=keep"
    );
    let dir = TestDir::new("custom-icon-directory");
    let path = dir.file(".directory", body);
    edit(dir.path(), Some("folder-code")).unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), updated);
}

#[test]
fn desktop_relative_paths_and_gio_attributes_are_bounded_to_supported_icons() {
    let dir = TestDir::new("custom-icon-paths");
    let inside = dir.file("custom icon.png", "");
    let outside = TestDir::new("custom-icon-outside");
    std::os::unix::fs::symlink(outside.file("escape.svg", ""), dir.join("escape.svg")).unwrap();
    assert_eq!(
        normalize(dir.path(), "custom icon.png").as_deref(),
        inside.to_str()
    );
    assert_eq!(normalize(dir.path(), "escape.svg"), None);
    assert_eq!(normalize(dir.path(), "../other.png"), None);
    assert_eq!(normalize(dir.path(), "file://host/tmp/icon.png"), None);
    assert_eq!(
        gio_icon(dir.path(), "  metadata::custom-icon: file://localhost/tmp/My%20Icon.webp\n  metadata::custom-icon-name: star").as_deref(),
        Some("/tmp/My Icon.webp")
    );
    assert_eq!(
        gio_icon(
            dir.path(),
            "  metadata::custom-icon: https://invalid/icon\n  metadata::custom-icon-name: star"
        )
        .as_deref(),
        Some("star")
    );
}
