//! Between the wire's `/C:/Users/me` and Windows' `C:\Users\me`, and into the wide text Win32 takes.
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

/// Win32 refuses a longer path unless it is spelled `\\?\`. A folder needs room for an 8.3 name inside it.
const MAX_PLAIN: usize = 247;

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// A path for Win32 file calls, of any length.
pub fn long(path: &Path) -> Vec<u16> {
    let text = path.as_os_str();
    if text.len() <= MAX_PLAIN {
        return wide(text);
    }
    // The verbatim form takes backslashes only and resolves nothing, so the path is spelled out in full first.
    let Ok(full) = std::path::absolute(path) else {
        return wide(text);
    };
    let plain = full.as_os_str().encode_wide();
    let prefix = match full.components().next() {
        Some(Component::Prefix(prefix)) => prefix.kind(),
        _ => return wide(text),
    };
    match prefix {
        Prefix::Disk(_) => r"\\?\".encode_utf16().chain(plain).chain([0]).collect(),
        Prefix::UNC(..) => r"\\?\UNC"
            .encode_utf16()
            .chain(plain.skip(1))
            .chain([0])
            .collect(),
        _ => wide(&full),
    }
}

/// Encodes `path` into a stack buffer for the common short path (`<= 247` units), sparing a heap allocation
/// on every file call; falls back to `long(path)` for deep paths.
pub fn with_long<R>(path: &Path, run: impl FnOnce(&[u16]) -> R) -> R {
    let text = path.as_os_str();
    if text.len() <= MAX_PLAIN {
        let mut stack = [0u16; MAX_PLAIN + 2];
        let mut len = 0usize;
        for unit in text.encode_wide() {
            if len >= MAX_PLAIN + 1 {
                let heap = long(path);
                return run(&heap);
            }
            stack[len] = unit;
            len += 1;
        }
        stack[len] = 0;
        return run(&stack[..=len]);
    }
    let heap = long(path);
    run(&heap)
}

pub fn from_wide(buffer: &[u16]) -> String {
    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// None is the root above every drive. Sample inputs: "/C:/Users", "C:\Users" and "//server/share".
pub fn to_native(wire: &str) -> Option<PathBuf> {
    if wire.is_empty() || wire == "/" || wire == "\\" {
        return None;
    }
    let bytes = wire.as_bytes();
    let drive_at = |at: usize| {
        bytes.get(at).is_some_and(u8::is_ascii_alphabetic) && bytes.get(at + 1) == Some(&b':')
    };
    let start = usize::from(!drive_at(0) && matches!(bytes[0], b'/' | b'\\') && drive_at(1));
    let mut native = wire[start..].replace('/', "\\");
    // Win32 finds a folder by name, not by the separator after it; `C:\` keeps the one that makes it a root.
    while native.len() > 3 && native.ends_with('\\') {
        native.pop();
    }
    // `C:` alone means the drive's current folder, not its root.
    if native.len() == 2 && drive_at(start) {
        native.push('\\');
    }
    Some(PathBuf::from(native))
}

pub fn to_wire(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!("//{share}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    let slashed = text.replace('\\', "/");
    let trimmed = slashed.trim_end_matches('/');
    if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    }
}

pub fn valid_leaf(name: &str) -> bool {
    const RESERVED: &[&str] = &["CON", "PRN", "AUX", "NUL"];
    let stem = name.split('.').next().unwrap_or("").trim_end();
    let port = |stem: &str| {
        let (head, digit) = stem.split_at_checked(3).unwrap_or((stem, ""));
        (head.eq_ignore_ascii_case("COM") || head.eq_ignore_ascii_case("LPT"))
            && matches!(digit.as_bytes(), [b'1'..=b'9'])
    };
    !name.is_empty()
        && name.encode_utf16().count() <= 255
        // Win32 drops these from the end, so the file made would not be the one named.
        && !name.ends_with(['.', ' '])
        && !name.chars().any(|c| c < ' ' || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        && !RESERVED.iter().any(|word| word.eq_ignore_ascii_case(stem))
        && !port(stem)
}

#[cfg(test)]
#[test]
fn both_spellings_name_one_file() {
    for (wire, native, back) in [
        ("/C:/Users/me", r"C:\Users\me", "/C:/Users/me"),
        (r"C:\Users\me", r"C:\Users\me", "/C:/Users/me"),
        ("/d:", r"d:\", "/d:"),
        ("/C:/Users/", r"C:\Users", "/C:/Users"),
        ("//server/share/a", r"\\server\share\a", "//server/share/a"),
    ] {
        let path = to_native(wire).unwrap();
        assert_eq!(path, Path::new(native), "{wire}");
        assert_eq!(to_wire(&path), back);
    }
    assert_eq!(to_native("/"), None);
    assert_eq!(to_wire(Path::new(r"\\?\C:\a")), "/C:/a");
}

#[cfg(test)]
#[test]
fn names_windows_would_change_are_refused() {
    for bad in [
        "", ".", "..", "a.", "a ", "a:b", "NUL", "nul.txt", "com1", "a\\b",
    ] {
        assert!(!valid_leaf(bad), "{bad:?}");
    }
    for good in ["a", ".gitignore", "console", "com10", "a.b c"] {
        assert!(valid_leaf(good), "{good:?}");
    }
}

#[cfg(test)]
#[test]
fn a_deep_path_is_spelled_verbatim() {
    let deep = format!(r"C:\{}", "d\\".repeat(200));
    assert!(from_wide(&long(Path::new(&deep))).starts_with(r"\\?\C:\d"));
    assert_eq!(from_wide(&long(Path::new(r"C:\a"))), r"C:\a");
}
