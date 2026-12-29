//! Windows path <-> wire text conversion helpers for `crate::bytename`.
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub(crate) fn path_text(path: &Path) -> Cow<'_, str> {
    let raw = path.to_string_lossy();
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let normalized = raw.replace('\\', "/");
        let trimmed = normalized.trim_end_matches('/');
        return Cow::Owned(format!("/{trimmed}"));
    }
    raw
}

pub(crate) fn text_path(text: &str) -> Cow<'_, Path> {
    let bytes = text.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'/'
        && bytes[1].is_ascii_alphabetic()
        && bytes[2] == b':'
    {
        let mut win = text[1..].replace('/', "\\");
        if win.len() == 2 {
            win.push('\\');
        }
        return Cow::Owned(PathBuf::from(win));
    }
    Cow::Borrowed(Path::new(text))
}

pub(crate) fn os_bytes(s: &OsStr) -> Cow<'_, [u8]> {
    Cow::Owned(s.to_string_lossy().into_owned().into_bytes())
}

pub(crate) fn os_from_bytes(raw: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(raw).into_owned())
}
