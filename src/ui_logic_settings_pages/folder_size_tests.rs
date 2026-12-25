use super::FolderSize;
use crate::jsondoc::parse;

#[test]
fn defaults_to_recursive_size_and_reads_valid_values() {
    for (text, expected) in [
        ("{}", FolderSize::Size),
        (r#"{"folderSize":"size"}"#, FolderSize::Size),
        (r#"{"folderSize":"items"}"#, FolderSize::Items),
        (r#"{"folderSize":"hidden"}"#, FolderSize::Size),
        (r#"{"folderSize":true}"#, FolderSize::Size),
        (r#"{"folderSize":null}"#, FolderSize::Size),
    ] {
        let doc = parse(text).unwrap();
        assert_eq!(FolderSize::from_settings(&doc), expected, "{text}");
    }
    assert_eq!(FolderSize::Size.as_str(), "size");
    assert_eq!(FolderSize::Items.as_str(), "items");
}
