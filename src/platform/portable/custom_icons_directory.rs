//! Folder icons where the system's own have no reader yet: none are found and none can be set.
use std::path::Path;

pub fn can_edit_directory(_path: &Path) -> bool {
    false
}

pub fn folder_icon(_path: &Path) -> Option<String> {
    None
}

pub fn probe_folder_icon(_path: &Path) -> Option<Option<String>> {
    Some(None)
}

pub(crate) fn edit(_path: &Path, _value: Option<&str>) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}
