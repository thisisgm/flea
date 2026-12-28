#[cfg(unix)]
use std::os::unix::ffi::OsStringExt;
use std::{
    borrow::Cow,
    ffi::OsString,
    path::{Path, PathBuf},
};

pub(crate) struct RawMount<'a> {
    pub(crate) majmin: &'a str,
    #[allow(dead_code)]
    pub(crate) root_escaped: &'a str,
    pub(crate) mount_escaped: &'a str,
    // Read by the backend binary; the library crate only consumes mount/fstype/majmin/source.
    #[allow(dead_code)]
    pub(crate) raw_options: &'a str,
    pub(crate) fstype: &'a str,
    pub(crate) source: &'a str,
    #[allow(dead_code)]
    pub(crate) super_options: &'a str,
}

// Sample: "24 1 8:1 / /mnt/data rw - ext4 /dev/sda1 rw" borrows every field with no allocation.
pub(crate) fn parse_borrowed(line: &str) -> Option<RawMount<'_>> {
    let mut fields = line.split_ascii_whitespace();
    let _id = fields.next()?;
    let _parent = fields.next()?;
    let majmin = fields.next()?;
    let root_escaped = fields.next()?;
    let mount_escaped = fields.next()?;
    let mut raw_options = "";
    let mut found_sep = false;
    if let Some(next) = fields.next() {
        if next == "-" {
            found_sep = true;
        } else {
            raw_options = next;
            for field in fields.by_ref() {
                if field == "-" {
                    found_sep = true;
                    break;
                }
            }
        }
    }
    if !found_sep {
        return None;
    }
    let fstype = fields.next()?;
    let end = (fstype.as_ptr() as usize - line.as_ptr() as usize) + fstype.len();
    let tail = &line[end..];
    // An empty mount source still has a field delimiter on each side.
    let (source, super_options) = if let Some(options) = tail.strip_prefix("  ") {
        (&tail[1..1], options.trim())
    } else {
        let source = fields.next()?;
        let end = (source.as_ptr() as usize - line.as_ptr() as usize) + source.len();
        (source, line[end..].trim())
    };
    Some(RawMount {
        majmin,
        root_escaped,
        mount_escaped,
        raw_options,
        fstype,
        source,
        super_options,
    })
}

pub(crate) fn unescape_path(field: &str) -> Cow<'_, Path> {
    if !field.as_bytes().contains(&b'\\') {
        return Cow::Borrowed(Path::new(field));
    }
    #[cfg(unix)]
    {
        Cow::Owned(PathBuf::from(OsString::from_vec(unescape(field))))
    }
    #[cfg(not(unix))]
    {
        Cow::Owned(PathBuf::from(OsString::from(
            String::from_utf8_lossy(&unescape(field)).into_owned(),
        )))
    }
}

// Sample: "24 1 8:1 / /mnt/data rw - ext4 /dev/sda1 rw" yields /mnt/data, ext4, 8:1 and /dev/sda1.
// Used by the library crate (custom_icons); the backend binary consumes parse_borrowed directly.
#[allow(dead_code)]
pub(crate) fn parse_line(line: &str) -> Option<(PathBuf, String, String, String)> {
    let raw = parse_borrowed(line)?;
    Some((
        unescape_path(raw.mount_escaped).into_owned(),
        raw.fstype.to_string(),
        raw.majmin.to_string(),
        raw.source.to_string(),
    ))
}

pub(crate) fn unescape(field: &str) -> Vec<u8> {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match octal_byte(bytes, i) {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    out
}

// Sample: `\040` is a space. Summed wide and refused above 255, because `\400` overflows a u8 mid-sum.
fn octal_byte(bytes: &[u8], i: usize) -> Option<u8> {
    if bytes[i] != b'\\' || i + 3 >= bytes.len() {
        return None;
    }
    let digits = &bytes[i + 1..=i + 3];
    if !digits.iter().all(|b| (b'0'..=b'7').contains(b)) {
        return None;
    }
    u8::try_from(
        digits
            .iter()
            .fold(0u32, |value, b| value * 8 + u32::from(b - b'0')),
    )
    .ok()
}
