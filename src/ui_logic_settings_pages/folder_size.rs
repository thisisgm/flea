//! What the Size column shows for a folder: recursive total bytes or 1st-level child item count (#533).
use crate::jsondoc::Json;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderSize {
    #[default]
    Size,
    Items,
}

impl FolderSize {
    pub const KEY: &'static str = "folderSize";

    pub fn from_settings(data: &Json) -> Self {
        match data.get(Self::KEY).and_then(Json::as_str) {
            Some("items") => Self::Items,
            _ => Self::Size,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Items => "items",
        }
    }
}

#[cfg(test)]
#[path = "folder_size_tests.rs"]
mod tests;
